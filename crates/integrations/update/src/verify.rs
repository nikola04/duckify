//! Is a package the one that Duckify's release workflow made?

use crate::UpdateError;
use aws_lc_rs::digest::{digest, SHA256};
use aws_lc_rs::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};

/// The hash of `file` from a manifest with a valid signature. `key` is an RSA public
/// key (PKCS#1 DER) in hex; the manifest is in the format of `shasum`.
pub(crate) fn signed_hash(
    key: &str,
    manifest: &[u8],
    signature: &[u8],
    file: &str,
) -> Result<String, UpdateError> {
    let key = from_hex(key).ok_or(UpdateError::Signature)?;
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key)
        .verify(manifest, signature)
        .map_err(|_| UpdateError::Signature)?;
    std::str::from_utf8(manifest)
        .ok()
        .and_then(|text| {
            text.lines()
                .filter_map(|line| line.split_once("  "))
                .find(|(_, name)| *name == file)
        })
        .map(|(hash, _)| hash.to_owned())
        .ok_or_else(|| UpdateError::Answer(format!("{file} is not in the manifest")))
}

pub(crate) fn matches(package: &[u8], hash: &str) -> bool {
    from_hex(hash).is_some_and(|h| h == digest(&SHA256, package).as_ref())
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    s.as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [a, b] => Some(digit(*a)? << 4 | digit(*b)?),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn sign(key: &KeyPair, text: &str) -> Vec<u8> {
        let mut signature = vec![0; key.public_modulus_len()];
        key.sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            text.as_bytes(),
            &mut signature,
        )
        .unwrap();
        signature
    }

    #[test]
    fn accepts_only_what_was_signed_with_our_key() {
        let ours = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let other = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let key = hex(ours.public_key().as_ref());
        let hash = hex(digest(&SHA256, b"package").as_ref());
        let manifest = format!("{hash}  Duckify-v2.dmg\n{}  other\n", "0".repeat(64));
        let good = sign(&ours, &manifest);
        let check = |key: &str, text: &str, signature: &[u8], file: &str| {
            signed_hash(key, text.as_bytes(), signature, file)
        };

        let signed = check(&key, &manifest, &good, "Duckify-v2.dmg").unwrap();
        assert!(matches(b"package", &signed));
        assert!(!matches(b"packagE", &signed));
        assert!(!matches(b"package", ""));

        // An older release's manifest does not name the new package.
        assert!(check(&key, &manifest, &good, "Duckify-v3.dmg").is_err());
        let changed = manifest.replace("other", "Duckify-v3.dmg");
        assert!(check(&key, &changed, &good, "Duckify-v3.dmg").is_err());
        let foreign = sign(&other, &manifest);
        assert!(check(&key, &manifest, &foreign, "Duckify-v2.dmg").is_err());
        assert!(check(&key, &manifest, b"", "Duckify-v2.dmg").is_err());
        assert!(check("", &manifest, &good, "Duckify-v2.dmg").is_err());
        assert!(check("zz", &manifest, &good, "Duckify-v2.dmg").is_err());
    }

    #[test]
    fn reads_hex() {
        assert_eq!(from_hex("00fFa1"), Some(vec![0, 255, 161]));
        assert_eq!(from_hex("abc"), None);
        assert_eq!(from_hex("+1"), None);
    }
}
