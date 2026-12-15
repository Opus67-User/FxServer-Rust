use std::{
    collections::BTreeSet,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ring::signature::{RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY, UnparsedPublicKey};
use serde::Deserialize;
use sha1::{Digest, Sha1};

const INVALID_EXTENSION: &str = "Ticket authorization failed. (2)";
const WRONG_GAME: &str = "CitizenFX ticket authorization failed. (3)";
const WRONG_SERVER: &str = "CitizenFX ticket authorization failed. (4)";
const MAX_ACTIVE_TICKETS: usize = 65_536;

pub(super) struct Verifier {
    key: UnparsedPublicKey<Vec<u8>>,
    server: String,
    used: Mutex<BTreeSet<(u64, u64)>>,
}

#[derive(Deserialize)]
struct Claims {
    gn: String,
    si: Option<String>,
    #[serde(default)]
    tk: Vec<String>,
    #[serde(default)]
    hw: Vec<String>,
}

impl Verifier {
    pub(super) fn configured() -> Option<Self> {
        let server = std::env::var("CFX_SERVER_ID").ok()?;
        let key = STANDARD
            .decode(std::env::var("CFX_TICKET_PUBLIC_KEY").ok()?)
            .ok()?;
        if server.trim().is_empty() || key.is_empty() {
            return None;
        }
        Some(Self {
            key: UnparsedPublicKey::new(&RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY, key),
            server,
            used: Mutex::default(),
        })
    }

    fn signed(&self, data: &[u8], signature: &[u8]) -> bool {
        let mut message = [2; 21];
        message[1..].copy_from_slice(&Sha1::digest(data));
        self.key.verify(&message, signature).is_ok()
    }

    pub(super) fn verify(
        &self,
        encoded: &str,
        guid: u64,
        intended: &str,
    ) -> Result<(Vec<String>, Vec<String>), &'static str> {
        let invalid = "Ticket authorization failed. Invalid ticket length.";
        let data = STANDARD.decode(encoded).map_err(|_| invalid)?;
        let header = data.get(..152).ok_or(invalid)?;
        if header[..4] != 16u32.to_le_bytes() {
            return Err("Ticket authorization failed. Invalid ticket length. (2)");
        }
        let expiry = u64::from_le_bytes(header[12..20].try_into().unwrap());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| invalid)?
            .as_secs();
        if expiry < now {
            return Err(
                "Ticket authorization failed. Ticket expired. Please check your server's system time.",
            );
        }
        if header[4..12] != guid.to_le_bytes() {
            return Err("Ticket authorization failed. Mismatching GUID.");
        }
        if header[20..24] != 128u32.to_le_bytes() {
            return Err("Ticket authorization failed. Invalid signature length.");
        }
        if !self.signed(&header[4..20], &header[24..]) {
            return Err("Ticket authorization failed. Invalid ticket signature.");
        }
        let extension = data.get(156..).ok_or(INVALID_EXTENSION)?;
        let size = u32::from_le_bytes(data[152..156].try_into().unwrap()) as usize;
        let (extra, signature) = extension.split_at_checked(size).ok_or(INVALID_EXTENSION)?;
        if signature.len() != 132
            || signature[..4] != 128u32.to_le_bytes()
            || !self.signed(&data[4..156 + size], &signature[4..])
        {
            return Err(INVALID_EXTENSION);
        }
        let json = extra.get(24..).ok_or(WRONG_GAME)?;
        let length = u32::from_le_bytes(extra[20..24].try_into().unwrap()) as usize;
        let claims: Claims = serde_json::from_slice(json.get(..length).ok_or(WRONG_GAME)?)
            .map_err(|_| WRONG_GAME)?;
        if claims.gn != intended {
            return Err(WRONG_GAME);
        }
        if claims.si.as_deref() != Some(&self.server) {
            return Err(WRONG_SERVER);
        }
        let hash: String = extra[..20]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut identifiers = vec![format!("license:{hash}")];
        for id in claims.tk {
            let (kind, value) = id.split_once(':').ok_or(INVALID_EXTENSION)?;
            if kind.is_empty()
                || value.is_empty()
                || kind == "ip"
                || id.chars().any(char::is_control)
            {
                return Err(INVALID_EXTENSION);
            }
            identifiers.push(id);
        }
        let mut used = self.used.lock().expect("ticket replay lock");
        while used.first().is_some_and(|&(end, _)| end < now) {
            used.pop_first();
        }
        if used.len() >= MAX_ACTIVE_TICKETS {
            return Err("Ticket authorization failed. Too many active tickets.");
        }
        if !used.insert((expiry, guid)) {
            return Err("Ticket authorization failed. Reused ticket.");
        }
        Ok((identifiers, claims.hw))
    }
}
