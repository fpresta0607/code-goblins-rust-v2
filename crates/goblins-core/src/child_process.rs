use std::{
    io,
    process::{Command, Stdio},
};
use url::Url;

const DESKTOP_SESSION: [&str; 8] = [
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "DESKTOP_SESSION",
    "WSL_DISTRO_NAME",
    "WSL_INTEROP",
];

pub const BASE_ENVIRONMENT: [&str; 45] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "TZ",
    "TERM",
    "COLORTERM",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "BROWSER",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "npm_config_registry",
    "npm_config_cache",
    "npm_config_userconfig",
    "npm_config_cafile",
    "npm_config_proxy",
    "npm_config_https_proxy",
    "npm_config_noproxy",
    "NPM_CONFIG_REGISTRY",
    "NPM_CONFIG_CACHE",
    "NPM_CONFIG_USERCONFIG",
    "NPM_CONFIG_CAFILE",
    "NPM_CONFIG_PROXY",
    "NPM_CONFIG_HTTPS_PROXY",
    "NPM_CONFIG_NOPROXY",
];

const LOADER_PREFIXES: [&str; 2] = ["LD_", "DYLD_"];
const LOADER_NAMES: [&str; 5] = [
    "GCONV_PATH",
    "LOCPATH",
    "NLSPATH",
    "HOSTALIASES",
    "RESOLV_HOST_CONF",
];

pub(crate) fn steers_the_loader(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    LOADER_PREFIXES
        .iter()
        .any(|prefix| upper.starts_with(prefix))
        || LOADER_NAMES.contains(&upper.as_str())
}

pub(crate) fn inherit(command: &mut Command, names: &[impl AsRef<str>]) {
    for name in names {
        if let Some(value) = std::env::var_os(name.as_ref()) {
            command.env(name.as_ref(), value);
        }
    }
}

pub fn open_in_browser(address: &str) -> io::Result<()> {
    let refused = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "only a local http address or an https address opens in the browser",
        )
    };
    let address = Url::parse(address).map_err(|_| refused())?;
    let allowed = match address.scheme() {
        "https" => true,
        "http" => matches!(address.host_str(), Some("127.0.0.1" | "localhost")),
        _ => false,
    };
    if !allowed || !address.username().is_empty() || address.password().is_some() {
        return Err(refused());
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = crate::agents::agent_process(opener);
    inherit(&mut command, &DESKTOP_SESSION);
    let opened = command
        .arg(address.as_str())
        .stdin(Stdio::null())
        .status()?;
    if opened.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{opener} could not open the address"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_starts_from_the_base_environment_only() {
        let printed = crate::agents::agent_process("/usr/bin/env")
            .output()
            .unwrap();
        let names: Vec<String> = String::from_utf8(printed.stdout)
            .unwrap()
            .lines()
            .filter_map(|line| line.split_once('=').map(|(name, _)| name.to_owned()))
            .collect();

        assert!(!names.is_empty());
        assert!(
            names
                .iter()
                .all(|name| BASE_ENVIRONMENT.contains(&name.as_str())),
            "{names:?}"
        );
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        assert!(!names.contains(&"CARGO_MANIFEST_DIR".to_owned()));
    }

    #[test]
    fn only_a_local_http_address_or_an_https_address_opens_in_the_browser() {
        for address in [
            "",
            "--help",
            "127.0.0.1:4729",
            "http://example.com/",
            "http://127.0.0.2:4729/",
            "http://0.0.0.0:4729/",
            "http://[::1]:4729/",
            "http://owner@127.0.0.1:4729/",
            "https://owner:pin@example.com/",
            "ftp://127.0.0.1/",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            let refused = open_in_browser(address).unwrap_err();

            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{address}");
        }
    }
}
