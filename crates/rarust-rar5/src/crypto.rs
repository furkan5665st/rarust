use aes::cipher::block::{BlockModeDecrypt, BlockModeEncrypt};
use aes::cipher::{Array, KeyIvInit};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::error::{Rar5Error, Result};

pub const DEFAULT_KDF_COUNT: u8 = 15;
pub const MAX_KDF_COUNT: u8 = 24;
pub const AES_BLOCK: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rar5KeyMaterial {
    pub key: [u8; 32],
    pub hash_key: [u8; 32],
    pub psw_check: [u8; 8],
}

impl Rar5KeyMaterial {
    pub fn check_data_12(&self) -> [u8; 12] {
        let digest = sha256(&self.psw_check);
        let mut out = [0u8; 12];
        out[..8].copy_from_slice(&self.psw_check);
        out[8..12].copy_from_slice(&digest[..4]);
        out
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn blake2sp_digest(data: &[u8]) -> [u8; 32] {
    let hash = blake2s_simd::blake2sp::blake2sp(data);
    *hash.as_array()
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(|e| Rar5Error::Io(std::io::Error::other(e.to_string())))?;
    Ok(out)
}

fn fold_password_check(value: &[u8; 32]) -> [u8; 8] {
    let mut psw_check = [0u8; 8];
    for (i, b) in value.iter().copied().enumerate() {
        psw_check[i % 8] ^= b;
    }
    psw_check
}

fn rar_password_compat(password: &str) -> &str {
    let mut units = 0usize;
    for (idx, ch) in password.char_indices() {
        let next = units + ch.len_utf16();
        if next > 127 {
            return &password[..idx];
        }
        units = next;
    }
    password
}

pub fn derive_rar5_material(
    password: &str,
    salt: &[u8; 16],
    kdf_count: u8,
) -> Result<Rar5KeyMaterial> {
    if kdf_count > MAX_KDF_COUNT {
        return Err(Rar5Error::Unsupported(format!(
            "KDF count {kdf_count} exceeds max {MAX_KDF_COUNT}"
        )));
    }
    let count = 1u32 << kdf_count;
    let pw = rar_password_compat(password);
    let mac_template =
        Hmac::<Sha256>::new_from_slice(pw.as_bytes()).expect("HMAC accepts any key length");

    let sign = |msg: &[u8]| -> [u8; 32] {
        let mut m = mac_template.clone();
        m.update(msg);
        m.finalize().into_bytes().into()
    };

    let mut salt_block = [0u8; 20];
    salt_block[..16].copy_from_slice(salt);
    salt_block[19] = 1;

    let mut u = sign(&salt_block);
    let mut fn_value = u;

    let mut key = [0u8; 32];
    let mut hash_key = [0u8; 32];
    let mut psw_check_value = [0u8; 32];

    for (rounds, output) in [
        (count.saturating_sub(1), &mut key),
        (16, &mut hash_key),
        (16, &mut psw_check_value),
    ] {
        for _ in 0..rounds {
            u = sign(&u);
            for (acc, next) in fn_value.iter_mut().zip(u.iter()) {
                *acc ^= *next;
            }
        }
        *output = fn_value;
    }

    Ok(Rar5KeyMaterial {
        key,
        hash_key,
        psw_check: fold_password_check(&psw_check_value),
    })
}

pub fn verify_password_check(material: &Rar5KeyMaterial, check_data: &[u8; 12]) -> bool {
    let expected_tag = sha256(&check_data[..8]);
    expected_tag[..4] == check_data[8..12] && material.psw_check == check_data[..8]
}

pub fn encrypt_aes256_cbc_padded(key: &[u8; 32], iv: &[u8; 16], plaintext: &[u8]) -> Vec<u8> {
    let padded_len = if plaintext.is_empty() {
        AES_BLOCK
    } else {
        plaintext.len().div_ceil(AES_BLOCK) * AES_BLOCK
    };
    let mut buf = vec![0u8; padded_len];
    buf[..plaintext.len()].copy_from_slice(plaintext);

    let mut enc = cbc::Encryptor::<aes::Aes256>::new(key.into(), iv.into());
    let (blocks, rest) = Array::<u8, _>::slice_as_chunks_mut(&mut buf);
    debug_assert!(rest.is_empty());
    enc.encrypt_blocks(blocks);
    buf
}

pub fn decrypt_aes256_cbc_inplace(key: &[u8; 32], iv: &[u8; 16], data: &mut [u8]) -> Result<()> {
    if !data.len().is_multiple_of(AES_BLOCK) {
        return Err(Rar5Error::Corrupt(
            "Encrypted RAR5 block is not 16-byte aligned".into(),
        ));
    }
    let mut dec = cbc::Decryptor::<aes::Aes256>::new(key.into(), iv.into());
    let (blocks, rest) = Array::<u8, _>::slice_as_chunks_mut(data);
    debug_assert!(rest.is_empty());
    dec.decrypt_blocks(blocks);
    Ok(())
}

pub fn convert_crc32_to_mac(value: u32, hash_key: &[u8; 32]) -> u32 {
    let mut m = Hmac::<Sha256>::new_from_slice(hash_key).expect("HMAC key");
    m.update(&value.to_le_bytes());
    let digest: [u8; 32] = m.finalize().into_bytes().into();
    let mut mac = 0u32;
    for (idx, b) in digest.iter().copied().enumerate() {
        mac ^= (b as u32) << ((idx & 3) * 8);
    }
    mac
}

pub fn convert_blake2_to_mac(value: [u8; 32], hash_key: &[u8; 32]) -> [u8; 32] {
    let mut m = Hmac::<Sha256>::new_from_slice(hash_key).expect("HMAC key");
    m.update(&value);
    m.finalize().into_bytes().into()
}
