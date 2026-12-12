use crate::Version;

pub const REPOSITORY: &str = "fpresta0607/code-goblins-rust-v2";

pub fn addresses(shell: &Version) -> Vec<String> {
    let releases = format!("https://github.com/{REPOSITORY}/releases");
    let stable = format!("{releases}/latest/download/latest.json");
    if shell.is_pre_release() {
        vec![format!("{releases}/download/preview/preview.json"), stable]
    } else {
        vec![stable]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::try_from(text.to_string()).expect("a release version")
    }

    #[test]
    fn a_stable_build_reads_only_the_stable_manifest() {
        let read = addresses(&version("2.0.0"));

        assert_eq!(
            read,
            [
                "https://github.com/fpresta0607/code-goblins-rust-v2/releases/latest/download/latest.json"
            ]
        );
    }

    #[test]
    fn a_pre_release_build_reads_the_preview_manifest_first_and_then_the_stable_one() {
        let read = addresses(&version("2.0.0-2"));

        assert_eq!(
            read,
            [
                "https://github.com/fpresta0607/code-goblins-rust-v2/releases/download/preview/preview.json",
                "https://github.com/fpresta0607/code-goblins-rust-v2/releases/latest/download/latest.json",
            ]
        );
    }

    #[test]
    fn every_address_is_https_on_github() {
        for shell in ["2.0.0", "2.0.0-2"] {
            for address in addresses(&version(shell)) {
                assert!(address.starts_with("https://github.com/"), "{address}");
            }
        }
    }
}
