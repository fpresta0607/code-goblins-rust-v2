use crate::{Version, key::UpdateKey};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{Error, Signature};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal(String);

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn refused(reason: impl Into<String>) -> Refusal {
    Refusal(reason.into())
}

fn signed_fields(comment: &str) -> Result<Vec<(&str, &str)>, Refusal> {
    comment
        .split('\t')
        .map(|part| {
            part.split_once(':').ok_or_else(|| {
                refused("the signature's signed comment is not a list of names and values")
            })
        })
        .collect()
}

pub fn verify(
    key: &UpdateKey,
    encoded_signature: &str,
    package: &[u8],
    offered: &Version,
) -> Result<(), Refusal> {
    let text = STANDARD
        .decode(encoded_signature.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| refused("the package's signature is not base64-encoded minisign text"))?;
    let signature = Signature::decode(&text)
        .map_err(|error| refused(format!("the package's signature cannot be read: {error}")))?;
    key.public
        .verify(package, &signature, false)
        .map_err(|error| match error {
            Error::UnexpectedKeyId => {
                refused("the package was signed with another key than this build's update key")
            }
            Error::UnexpectedAlgorithm => {
                refused("the package's signature is not a prehashed minisign signature")
            }
            _ => refused("the package's signature does not verify against this build's update key"),
        })?;
    let fields = signed_fields(signature.trusted_comment())?;
    let versions: Vec<&str> = fields
        .iter()
        .filter(|(name, _)| *name == "version")
        .map(|(_, value)| *value)
        .collect();
    let [signed] = versions.as_slice() else {
        return Err(refused(
            "the signature does not name exactly one version, so it could belong to another release",
        ));
    };
    match Version::try_from((*signed).to_string()) {
        Ok(signed) if signed == *offered => Ok(()),
        _ => Err(refused(format!(
            "the package was signed for version {signed}, not the offered {offered}"
        ))),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::key;
    use std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
    };
    use tempfile::TempDir;

    fn openssl(arguments: &[&str]) -> Vec<u8> {
        let output = Command::new("openssl")
            .args(arguments)
            .output()
            .expect("openssl runs");
        assert!(
            output.status.success(),
            "openssl {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    fn text(path: &Path) -> &str {
        path.to_str().expect("a UTF-8 path")
    }

    pub(crate) struct Signer {
        folder: TempDir,
        pem: PathBuf,
        keynum: [u8; 8],
        raw_public: Vec<u8>,
    }

    impl Signer {
        pub(crate) fn new() -> Self {
            Self::with_keynum(*b"goblins1")
        }

        pub(crate) fn with_keynum(keynum: [u8; 8]) -> Self {
            let folder = TempDir::new().expect("a temporary folder");
            let pem = folder.path().join("throwaway.pem");
            openssl(&["genpkey", "-algorithm", "ED25519", "-out", text(&pem)]);
            let der = openssl(&["pkey", "-in", text(&pem), "-pubout", "-outform", "DER"]);
            let raw_public = der[der.len() - 32..].to_vec();
            Self {
                folder,
                pem,
                keynum,
                raw_public,
            }
        }

        pub(crate) fn encoded_public_key(&self) -> String {
            let mut bytes = b"Ed".to_vec();
            bytes.extend(self.keynum);
            bytes.extend(&self.raw_public);
            STANDARD.encode(format!(
                "untrusted comment: minisign public key\n{}\n",
                STANDARD.encode(bytes)
            ))
        }

        pub(crate) fn key(&self) -> UpdateKey {
            key::from_encoded(&self.encoded_public_key()).expect("a throwaway key")
        }

        fn raw_sign(&self, message: &[u8]) -> Vec<u8> {
            let path = self.folder.path().join("message.bin");
            fs::write(&path, message).expect("a written message");
            openssl(&[
                "pkeyutl",
                "-sign",
                "-inkey",
                text(&self.pem),
                "-rawin",
                "-in",
                text(&path),
            ])
        }

        fn blake2b(&self, package: &[u8]) -> Vec<u8> {
            let path = self.folder.path().join("package.bin");
            fs::write(&path, package).expect("a written package");
            openssl(&["dgst", "-blake2b512", "-binary", text(&path)])
        }

        pub(crate) fn sign(&self, package: &[u8], comment: &str) -> String {
            let signature = self.raw_sign(&self.blake2b(package));
            let mut signed_comment = signature.clone();
            signed_comment.extend(comment.as_bytes());
            let comment_signature = self.raw_sign(&signed_comment);
            let mut line = b"ED".to_vec();
            line.extend(self.keynum);
            line.extend(&signature);
            STANDARD.encode(format!(
                "untrusted comment: signature from a throwaway key\n{}\ntrusted comment: {comment}\n{}\n",
                STANDARD.encode(line),
                STANDARD.encode(comment_signature)
            ))
        }

        pub(crate) fn sign_release(&self, package: &[u8], version: &str) -> String {
            self.sign(
                package,
                &format!(
                    "timestamp:1765500000\tfile:Code-Goblins_{version}_amd64.deb\tversion:{version}"
                ),
            )
        }
    }

    fn version(text: &str) -> Version {
        Version::try_from(text.to_string()).expect("a release version")
    }

    const PACKAGE: &[u8] = b"a package of Code Goblins 2.1.0";

    #[test]
    fn a_package_signed_by_the_configured_key_for_the_offered_version_verifies() {
        let signer = Signer::new();
        let signature = signer.sign_release(PACKAGE, "2.1.0");

        let verified = verify(&signer.key(), &signature, PACKAGE, &version("2.1.0"));

        assert_eq!(verified, Ok(()));
    }

    #[test]
    fn a_package_that_changed_after_signing_is_refused() {
        let signer = Signer::new();
        let signature = signer.sign_release(PACKAGE, "2.1.0");

        let verified = verify(
            &signer.key(),
            &signature,
            b"a package of Code Goblins 2.1.1",
            &version("2.1.0"),
        );

        assert_eq!(
            verified,
            Err(refused(
                "the package's signature does not verify against this build's update key"
            ))
        );
    }

    #[test]
    fn a_package_signed_by_another_key_is_refused() {
        let configured = Signer::new();
        let other = Signer::with_keynum(*b"stranger");
        let signature = other.sign_release(PACKAGE, "2.1.0");

        let verified = verify(&configured.key(), &signature, PACKAGE, &version("2.1.0"));

        assert_eq!(
            verified,
            Err(refused(
                "the package was signed with another key than this build's update key"
            ))
        );
    }

    #[test]
    fn another_key_with_the_same_key_number_is_refused_too() {
        let configured = Signer::new();
        let impostor = Signer::new();
        let signature = impostor.sign_release(PACKAGE, "2.1.0");

        let verified = verify(&configured.key(), &signature, PACKAGE, &version("2.1.0"));

        assert!(verified.is_err());
    }

    #[test]
    fn a_signature_for_an_older_release_offered_as_a_newer_one_is_refused() {
        let signer = Signer::new();
        let signature = signer.sign_release(PACKAGE, "2.0.0");

        let verified = verify(&signer.key(), &signature, PACKAGE, &version("2.1.0"));

        assert_eq!(
            verified,
            Err(refused(
                "the package was signed for version 2.0.0, not the offered 2.1.0"
            ))
        );
    }

    #[test]
    fn a_signature_that_names_no_version_or_two_is_refused() {
        let signer = Signer::new();
        for comment in [
            "timestamp:1765500000\tfile:Code-Goblins_2.1.0_amd64.deb",
            "version:2.1.0\tversion:2.1.0",
        ] {
            let signature = signer.sign(PACKAGE, comment);

            let verified = verify(&signer.key(), &signature, PACKAGE, &version("2.1.0"));

            assert!(
                verified
                    .as_ref()
                    .is_err_and(|refusal| refusal.0.contains("exactly one version")),
                "{comment}: {verified:?}"
            );
        }
    }

    #[test]
    fn a_signed_comment_that_was_changed_is_refused() {
        let signer = Signer::new();
        let signature = signer.sign_release(PACKAGE, "2.0.0");
        let decoded = String::from_utf8(STANDARD.decode(&signature).unwrap()).unwrap();
        let forged = STANDARD.encode(decoded.replace("version:2.0.0", "version:2.1.0"));

        let verified = verify(&signer.key(), &forged, PACKAGE, &version("2.1.0"));

        assert_eq!(
            verified,
            Err(refused(
                "the package's signature does not verify against this build's update key"
            ))
        );
    }

    #[test]
    fn a_signature_that_is_not_minisign_text_is_refused() {
        let signer = Signer::new();
        for signature in ["", "not base64", &STANDARD.encode("hello")] {
            let verified = verify(&signer.key(), signature, PACKAGE, &version("2.1.0"));

            assert!(verified.is_err(), "{signature:?}");
        }
    }
}
