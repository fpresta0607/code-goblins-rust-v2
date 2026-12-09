use aws_lc_rs::{hmac, rand};
use std::net::SocketAddr;

pub const PATH: &str = "/v2/engine-challenge";
pub const NONCE_HEX_LENGTH: usize = 64;
const CONTEXT: &[u8] = b"goblins-engine-challenge:";

fn signed(nonce: &str, address: SocketAddr) -> Vec<u8> {
    [
        CONTEXT,
        nonce.as_bytes(),
        format!("http://{address}").as_bytes(),
    ]
    .concat()
}

fn key(instance: &str) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, instance.as_bytes())
}

pub fn is_nonce(nonce: &str) -> bool {
    nonce.len() == NONCE_HEX_LENGTH
        && nonce
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn fresh_nonce() -> Option<String> {
    let mut nonce = [0_u8; NONCE_HEX_LENGTH / 2];
    rand::fill(&mut nonce).ok()?;
    Some(hex::encode(nonce))
}

pub fn answer(instance: &str, nonce: &str, address: SocketAddr) -> String {
    hex::encode(hmac::sign(&key(instance), &signed(nonce, address)).as_ref())
}

pub fn proves(instance: &str, nonce: &str, address: SocketAddr, proof: &str) -> bool {
    hex::decode(proof)
        .is_ok_and(|proof| hmac::verify(&key(instance), &signed(nonce, address), &proof).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSTANCE: &str = "fixture-instance";

    #[test]
    fn only_the_holder_of_the_token_answering_this_nonce_for_this_address_proves_itself() {
        let nonce = fresh_nonce().unwrap();
        let address: SocketAddr = "127.0.0.1:41234".parse().unwrap();
        let other_address: SocketAddr = "127.0.0.1:41235".parse().unwrap();
        let old_nonce = fresh_nonce().unwrap();

        let proof = answer(INSTANCE, &nonce, address);

        assert!(proves(INSTANCE, &nonce, address, &proof));
        for (case, forged) in [
            ("another address", answer(INSTANCE, &nonce, other_address)),
            ("an old nonce", answer(INSTANCE, &old_nonce, address)),
            ("another token", answer("another-instance", &nonce, address)),
            ("cut short", proof[..proof.len() - 2].to_owned()),
            ("not hex", "zz".repeat(32)),
            ("empty", String::new()),
        ] {
            assert!(!proves(INSTANCE, &nonce, address, &forged), "{case}");
        }
        assert_ne!(nonce, old_nonce);
    }

    #[test]
    fn a_nonce_is_exactly_sixty_four_lowercase_hex_characters() {
        for (nonce, is_valid) in [
            ("a".repeat(64), true),
            ("0123456789abcdef".repeat(4), true),
            ("a".repeat(63), false),
            ("a".repeat(65), false),
            ("A".repeat(64), false),
            ("g".repeat(64), false),
            (String::new(), false),
        ] {
            assert_eq!(is_nonce(&nonce), is_valid, "{nonce}");
        }
        assert!(is_nonce(&fresh_nonce().unwrap()));
    }
}
