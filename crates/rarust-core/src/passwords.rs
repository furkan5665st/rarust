use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::Hmac;
use pbkdf2::pbkdf2;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::config::app_data_dir;
use crate::security::build_mask_set;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordRecord {
    pub password: String,
    pub label: String,
    pub archive_masks: String,
    pub accept_without_confirmation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PasswordVault {
    pub records: Vec<PasswordRecord>,
    pub autocomplete: bool,
    pub autodetect: bool,
    pub has_master_password: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredVaultFile {
    encrypted: bool,
    salt: Vec<u8>,
    nonce: Vec<u8>,
    payload: Vec<u8>,
}

fn vault_path() -> PathBuf {
    app_data_dir().join("passwords.json")
}

fn derive_vault_key(master_password: &str, salt: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    let _ = pbkdf2::<Hmac<Sha256>>(master_password.as_bytes(), salt, 100_000, &mut key);
    key
}

pub fn vault_requires_master_password() -> bool {
    let p = vault_path();
    if let Ok(txt) = std::fs::read_to_string(p) {
        if let Ok(stored) = serde_json::from_str::<StoredVaultFile>(&txt) {
            return stored.encrypted;
        }
    }
    false
}

pub fn load_vault(master_password: Option<&str>) -> anyhow::Result<PasswordVault> {
    let p = vault_path();
    if !p.exists() {
        return Ok(PasswordVault {
            records: Vec::new(),
            autocomplete: true,
            autodetect: true,
            has_master_password: false,
        });
    }
    let txt = std::fs::read_to_string(&p)?;
    if let Ok(plain) = serde_json::from_str::<PasswordVault>(&txt) {
        return Ok(plain);
    }
    let stored: StoredVaultFile = serde_json::from_str(&txt)?;
    if !stored.encrypted {
        let v: PasswordVault = serde_json::from_slice(&stored.payload)?;
        return Ok(v);
    }
    let mp = master_password.ok_or_else(|| anyhow::anyhow!("Master password required"))?;
    let key = derive_vault_key(mp, &stored.salt);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| anyhow::anyhow!("Cipher init failed: {e}"))?;
    let nonce = Nonce::try_from(stored.nonce.as_slice())
        .map_err(|_| anyhow::anyhow!("Invalid vault nonce"))?;
    let decrypted = cipher
        .decrypt(&nonce, stored.payload.as_ref())
        .map_err(|_| anyhow::anyhow!("Invalid master password"))?;
    let mut v: PasswordVault = serde_json::from_slice(&decrypted)?;
    v.has_master_password = true;
    Ok(v)
}

pub fn save_vault(vault: &PasswordVault, master_password: Option<&str>) -> anyhow::Result<()> {
    let p = vault_path();
    if let Some(par) = p.parent() {
        std::fs::create_dir_all(par)?;
    }
    if let Some(mp) = master_password.filter(|s| !s.is_empty()) {
        let mut salt = [0u8; 16];
        let mut nonce_bytes = [0u8; 12];
        getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!(e.to_string()))?;
        getrandom::fill(&mut nonce_bytes).map_err(|e| anyhow::anyhow!(e.to_string()))?;
        let key = derive_vault_key(mp, &salt);
        let cipher = Aes256Gcm::new_from_slice(&key)
            .map_err(|e| anyhow::anyhow!("Cipher init failed: {e}"))?;
        let mut v_clone = vault.clone();
        v_clone.has_master_password = true;
        let plain = serde_json::to_vec(&v_clone)?;
        let ct = cipher
            .encrypt(&Nonce::from(nonce_bytes), plain.as_ref())
            .map_err(|e| anyhow::anyhow!("Encrypt failed: {e}"))?;
        let wrapper = StoredVaultFile {
            encrypted: true,
            salt: salt.to_vec(),
            nonce: nonce_bytes.to_vec(),
            payload: ct,
        };
        std::fs::write(p, serde_json::to_string_pretty(&wrapper)?)?;
    } else {
        let mut v_clone = vault.clone();
        v_clone.has_master_password = false;
        std::fs::write(p, serde_json::to_string_pretty(&v_clone)?)?;
    }
    Ok(())
}

pub fn reset_vault() -> anyhow::Result<()> {
    let p = vault_path();
    if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

pub fn candidate_passwords_for_archive(vault: &PasswordVault, archive_path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let name_lower = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let full_lower = archive_path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();

    for rec in &vault.records {
        if !rec.archive_masks.trim().is_empty() {
            let set = build_mask_set(&rec.archive_masks);
            if set.is_match(&name_lower) || set.is_match(&full_lower) {
                out.push(rec.password.clone());
            }
        }
    }
    if vault.autodetect {
        for rec in &vault.records {
            if !out.contains(&rec.password) {
                out.push(rec.password.clone());
            }
        }
    }
    out
}
