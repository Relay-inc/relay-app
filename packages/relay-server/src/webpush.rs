//! Web Push message encryption (RFC 8291, the aes128gcm content coding of RFC 8188): a push for a phone that gave its
//! keys is sealed for that phone alone, so the distributor (ntfy.sh, a public server) carries ciphertext only. The
//! phone's UnifiedPush connector opens it with the private key it never shares.

use ring::{aead, agreement, hmac, rand::{SecureRandom, SystemRandom}};

/// The record size the header names; a push is one record, so the sealed text has to fit in it.
const RS: u32 = 4096;

fn hmac256(key: &[u8], data: &[u8]) -> Vec<u8> { hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), data).as_ref().to_vec() }

/// The content key and nonce (RFC 8291 3.4) from the ECDH secret, the phone's auth secret, both public keys (65 bytes,
/// uncompressed) and the record's salt.
fn derive(ecdh: &[u8], auth: &[u8], ua_pub: &[u8], as_pub: &[u8], salt: &[u8]) -> ([u8; 16], [u8; 12]) {
    let prk_key = hmac256(auth, ecdh);
    let info = [b"WebPush: info\0".as_slice(), ua_pub, as_pub, &[1]].concat();
    let ikm = hmac256(&prk_key, &info);
    let prk = hmac256(salt, &ikm);
    let cek = hmac256(&prk, b"Content-Encoding: aes128gcm\0\x01");
    let nonce = hmac256(&prk, b"Content-Encoding: nonce\0\x01");
    (cek[..16].try_into().expect("32 bytes"), nonce[..12].try_into().expect("32 bytes"))
}

/// The message: the header (salt, record size, the server's public key as key id), then the text with its last-record
/// delimiter (0x02), sealed with AES-128-GCM.
fn seal(ecdh: &[u8], auth: &[u8], ua_pub: &[u8], as_pub: &[u8], salt: &[u8; 16], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let (cek, nonce) = derive(ecdh, auth, ua_pub, as_pub, salt);
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(|_| "bad content key")?);
    let mut record = [plaintext, &[2]].concat();
    key.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut record).map_err(|_| "sealing failed")?;
    Ok([salt.as_slice(), &RS.to_be_bytes(), &[as_pub.len() as u8], as_pub, &record].concat())
}

/// Seal `plaintext` for the phone whose public key (`ua_pub`, uncompressed P-256) and auth secret it gave: a fresh
/// server key and salt each time.
pub fn encrypt(ua_pub: &[u8], auth: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    // the delimiter and the 16-byte tag share the one record with the text
    if plaintext.len() + 17 > RS as usize { return Err("too long for one push".into()); }
    let rng = SystemRandom::new();
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| "no randomness")?;
    let me = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).map_err(|_| "no key")?;
    let as_pub = me.compute_public_key().map_err(|_| "no key")?.as_ref().to_vec();
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, ua_pub);
    let ecdh = agreement::agree_ephemeral(me, &peer, |s| s.to_vec()).map_err(|_| "not a P-256 public key")?;
    seal(&ecdh, auth, ua_pub, &as_pub, &salt, plaintext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};

    fn b(s: &str) -> Vec<u8> { B64.decode(s).unwrap() }

    // RFC 8291 Appendix A
    const PLAIN: &str = "V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24";
    const AS_PUB: &str = "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
    const UA_PUB: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const SALT: &str = "DGv6ra1nlYgDCS1FRnbzlw";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
    const ECDH: &str = "kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs";
    const HEADER: &str = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
    const SEALED: &str = "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ";

    #[test]
    fn the_keys_are_the_rfcs() {
        let (cek, nonce) = derive(&b(ECDH), &b(AUTH), &b(UA_PUB), &b(AS_PUB), &b(SALT));
        assert_eq!(cek.to_vec(), b("oIhVW04MRdy2XN9CiKLxTg"));
        assert_eq!(nonce.to_vec(), b("4h_95klXJ5E_qnoN"));
    }

    #[test]
    fn the_message_is_the_rfcs() {
        let salt: [u8; 16] = b(SALT).try_into().unwrap();
        let out = seal(&b(ECDH), &b(AUTH), &b(UA_PUB), &b(AS_PUB), &salt, &b(PLAIN)).unwrap();
        assert_eq!(out, [b(HEADER), b(SEALED)].concat());
    }

    #[test]
    fn a_fresh_message_has_the_header_and_refuses_a_bad_key() {
        let out = encrypt(&b(UA_PUB), &b(AUTH), b"hello").unwrap();
        assert_eq!(&out[16..21], &[0, 0, 16, 0, 65]);
        assert_eq!(out.len(), 86 + 5 + 1 + 16);
        assert!(encrypt(&[4; 65], &b(AUTH), b"hello").is_err());
        assert!(encrypt(&b(UA_PUB), &b(AUTH), &[0; 4096]).is_err());
    }
}
