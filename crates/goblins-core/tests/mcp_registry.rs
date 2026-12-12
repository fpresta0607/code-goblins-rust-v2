use goblins_core::integrations::mcp_registry::{
    MAX_MANIFEST_BYTES, SCHEMA, parse, pinned_package_version,
};
use serde_json::{Value, json};

fn package(registry: &str, name: &str) -> Value {
    json!({
        "$schema": SCHEMA, "name":"io.example/weather", "description":"Weather", "version":"1.0.0",
        "packages":[{"registryType":registry,"identifier":name,"version":"2.3.4","transport":{"type":"stdio"}}]
    })
}

fn review(manifest: &Value) -> Option<Value> {
    let root = tempfile::tempdir().unwrap();
    parse(
        &manifest.to_string(),
        root.path().into(),
        vec!["forecast".into()],
    )
    .ok()
    .map(|entry| serde_json::to_value(entry).unwrap())
}

#[test]
fn only_fixed_launchers_and_exact_packages_reach_the_review() {
    for (registry, name, launcher, pin) in [
        ("npm", "@example/weather", "npx", "@example/weather@2.3.4"),
        ("pypi", "weather-mcp", "uvx", "weather-mcp==2.3.4"),
        (
            "oci",
            "docker.io/example/weather",
            "docker",
            "docker.io/example/weather:2.3.4",
        ),
    ] {
        let mut manifest = package(registry, name);
        manifest["packages"][0]["runtimeHint"] = launcher.into();
        let entry = review(&manifest).unwrap();
        let transport = &entry["server"]["transport"];
        assert_eq!(transport["executable"], launcher);
        assert_eq!(
            transport["arguments"].as_array().unwrap().last().unwrap()["value"],
            pin
        );
        assert_eq!(entry["server"]["allowed_tools"], json!(["forecast"]));
        assert_eq!(entry["server"]["approval_required"], true);
        assert_eq!(entry["environment"]["mode"], "allowlist");
        assert_eq!(
            entry["environment"]["project_roots"],
            entry["server"]["project_roots"]
        );
    }
    let mut image = package("oci", "ghcr.io/example/weather:2.3.4");
    image["packages"][0]
        .as_object_mut()
        .unwrap()
        .remove("version");
    assert!(review(&image).is_some());
}

#[test]
fn the_connector_package_pin_is_independent_of_the_manifest_version_or_label() {
    let root = tempfile::tempdir().unwrap();
    for (registry, name) in [
        ("npm", "@example/weather"),
        ("pypi", "weather-mcp"),
        ("oci", "ghcr.io/example/weather"),
    ] {
        let document = package(registry, name).to_string();
        let mut server = parse(&document, root.path().into(), vec![]).unwrap().server;
        server.label = "Weather 9.9.9".into();
        assert_eq!(pinned_package_version(&server), Some("2.3.4"));
        server.is_registry_import = false;
        assert_eq!(pinned_package_version(&server), None);
    }
}

#[test]
fn malformed_ambiguous_and_oversized_manifests_are_refused_before_import() {
    let entry = package("npm", "weather");
    let mut source = entry.to_string();
    source.push_str(&" ".repeat(MAX_MANIFEST_BYTES - source.len()));
    let root = tempfile::tempdir().unwrap();
    let read = |text: &str| parse(text, root.path().into(), vec![]);
    assert!(read(&source).unwrap().server.allowed_tools.is_empty());
    source.push(' ');
    assert!(read(&source).err().unwrap().to_string().contains("64 KiB"));
    for text in ["", "null", "[]", "{", "{}", r#"{"name":"a","name":"b"}"#] {
        assert!(read(text).is_err());
    }
    for (key, value) in [
        ("$schema", json!("latest")),
        ("version", json!("1.*")),
        ("version", json!("latest")),
        ("name", json!("weather")),
        ("description", json!("")),
        ("packages", json!([])),
        ("command", json!("sh")),
        ("allowed_tools", json!(["write"])),
        (
            "remotes",
            json!([{"type":"streamable-http","url":"https://example.org"}]),
        ),
    ] {
        let mut changed = entry.clone();
        changed[key] = value;
        assert!(review(&changed).is_none(), "{key}");
    }
    assert!(parse(&entry.to_string(), root.path().into(), vec!["*".into()]).is_err());
}

#[test]
fn arbitrary_launchers_sources_transports_and_arguments_never_run() {
    for (registry, identifier) in [
        ("npm", "../weather"),
        ("npm", "--eval"),
        ("npm", "weather@latest"),
        ("npm", "bash"),
        ("npm", "https://example.org"),
        ("pypi", "weather;sh"),
        ("pypi", "-c"),
        ("oci", "docker.io/example/weather:latest"),
        ("oci", "example/weather"),
        ("oci", "docker.io/example/weather:2.3.5"),
        ("nuget", "weather"),
    ] {
        assert!(review(&package(registry, identifier)).is_none());
    }
    for (key, value) in [
        ("version", json!(null)),
        ("version", json!("^1.2.3")),
        ("version", json!("latest")),
        ("runtimeHint", json!("/bin/sh")),
        ("runtimeHint", json!("bash")),
        ("runtimeHint", json!("node")),
        ("registryBaseUrl", json!("https://another.example")),
        ("executable", json!("sh")),
        ("transport", json!({"type":"sse"})),
        ("environmentVariables", json!([{"name":"NODE_OPTIONS"}])),
        ("environmentVariables", json!([{"name":"PATH"}])),
        ("environmentVariables", json!([{"name":"A"},{"name":"A"}])),
    ] {
        let mut entry = package("npm", "weather");
        entry["packages"][0][key] = value;
        assert!(review(&entry).is_none(), "{key}");
    }
    for field in ["runtimeArguments", "packageArguments"] {
        for value in ["-e", "-c", "--eval", "--eval=code", "--entrypoint"] {
            let mut entry = package("npm", "weather");
            entry["packages"][0][field] = json!([{"type":"positional","value":value}]);
            assert!(review(&entry).is_none());
        }
    }
}

#[test]
fn only_fixed_credential_free_https_streamable_remotes_are_reviewed() {
    let mut entry = package("npm", "weather");
    entry.as_object_mut().unwrap().remove("packages");
    let url = "https://weather.example/mcp";
    entry["remotes"] = json!([{"type":"streamable-http","url":url}]);
    let imported = review(&entry).unwrap();
    assert_eq!(
        imported["server"]["transport"],
        json!({"kind":"http","url":url})
    );
    assert!(imported["environment"].is_null());
    for (key, value) in [
        ("type", json!("sse")),
        ("url", json!("http://weather.example")),
        ("url", json!("https://{host}/mcp")),
        ("url", json!("https://user@weather.example")),
        ("url", json!("https://weather.example/?key=hidden")),
        ("headers", json!([{"name":"Authorization"}])),
        ("redirect", json!("https://other.example")),
    ] {
        let mut changed = entry.clone();
        changed["remotes"][0][key] = value;
        assert!(review(&changed).is_none(), "{key}");
    }
}

#[test]
fn registry_references_belong_to_the_package_and_registry() {
    let reference = |registry, identifier| {
        let mut entry = package(registry, identifier);
        entry["packages"][0]["environmentVariables"] = json!([{"name":"WEATHER_KEY"}]);
        let imported = review(&entry).unwrap();
        imported["environment"]["set"]["WEATHER_KEY"]["reference"]["name"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let original = reference("npm", "weather");
    assert_ne!(original, reference("npm", "other"));
    assert_ne!(original, reference("pypi", "weather"));
    assert_eq!(original, reference("npm", "weather"));
}

#[test]
fn registry_rejects_launcher_configuration_even_as_secret_references() {
    for name in [
        "UV_INDEX",
        "uV_CACHE_DIR",
        "docker_HOST",
        "DOCKER_CONFIG",
        "npm_config_registry",
        "NPM_CONFIG_CACHE",
        "ComSpec",
        "path",
        "Node_Options",
        "PYTHONPATH",
        "ld_preload",
    ] {
        let mut entry = package("npm", "weather");
        entry["packages"][0]["environmentVariables"] = json!([{"name":name,"isSecret":true}]);
        assert!(review(&entry).is_none(), "{name}");
    }
}

#[test]
fn registry_images_require_a_dotted_host_or_an_explicit_port() {
    for image in [
        "foo-bar/img",
        "foo/img:2.3.4",
        "foo:0/img",
        "foo:65536/img",
        "foo:bad/img",
    ] {
        assert!(review(&package("oci", image)).is_none(), "{image}");
    }
    for image in [
        "foo-bar.example/img",
        "foo-bar:5000/img",
        "foo:5000/img:2.3.4",
    ] {
        let imported = review(&package("oci", image)).unwrap();
        let args = imported["server"]["transport"]["arguments"]
            .as_array()
            .unwrap();
        assert_eq!(
            args.last().unwrap()["value"],
            format!("{}:2.3.4", image.trim_end_matches(":2.3.4"))
        );
    }
}

#[test]
fn registry_rejects_local_addresses_before_any_lookup() {
    for host in [
        "localhost",
        "LOCALHOST.",
        "foo.localhost",
        "127.1",
        "2130706433",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.1.1",
        "[::1]",
        "[fd00::1]",
        "[fe80::1]",
        "[::ffff:127.0.0.1]",
    ] {
        let entry = json!({
            "$schema":SCHEMA,"name":"io.example/weather","version":"1.0.0","description":"Forecast",
            "remotes":[{"type":"streamable-http","url":format!("https://{host}:8443/mcp")}]
        });
        assert!(review(&entry).is_none(), "{host}");
    }
}
