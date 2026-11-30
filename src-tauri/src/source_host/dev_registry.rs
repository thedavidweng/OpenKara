use super::{network, types::*};

pub(super) fn from_environment(config: &mut HostConfig) -> HostResult<()> {
    let read = |name| match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(network::invalid()),
    };
    let origins = read("OPENKARA_DEV_TRUSTED_REGISTRY_ORIGINS")?;
    let registry = read("OPENKARA_DEV_OFFICIAL_REGISTRY_URL")?;
    configure(
        config,
        origins.as_deref().unwrap_or_default(),
        registry.as_deref(),
    )
}

pub(super) fn configure(
    config: &mut HostConfig,
    origins: &str,
    registry: Option<&str>,
) -> HostResult<()> {
    let mut trusted = Vec::new();
    for entry in origins
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let url = reqwest::Url::parse(entry).map_err(|_| network::invalid())?;
        if !matches!(url.scheme(), "http" | "https")
            || url.origin().ascii_serialization() != entry
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(network::invalid());
        }
        trusted.push(entry.to_owned());
    }
    config.dev_trusted_registry_origins = trusted;
    if let Some(registry) = registry.filter(|value| !value.is_empty()) {
        network::configured_origin(config, registry)?;
        let url = reqwest::Url::parse(registry).map_err(|_| network::invalid())?;
        if url.fragment().is_some() {
            return Err(network::invalid());
        }
        config.official_registry = Some(StoredRegistry {
            url: url.to_string(),
            registry_id: OFFICIAL_REGISTRY_ID.into(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{network, types::*};
    use super::configure;

    fn config(origins: &str, registry: Option<&str>) -> HostResult<HostConfig> {
        let mut config = HostConfig::fixture("unused".into(), "0.21.0".into());
        configure(&mut config, origins, registry)?;
        Ok(config)
    }

    #[test]
    fn dev_trust_is_exact_and_invalid_configuration_fails_closed() {
        for origins in ["", " "] {
            let config = config(origins, None).unwrap();
            assert!(network::configured_origin(&config, "http://127.0.0.1:43101/x").is_err());
        }
        let config = config("http://127.0.0.1:43101", None).unwrap();
        assert!(network::configured_origin(&config, "http://127.0.0.1:43101/x").is_ok());
        for url in [
            "http://127.0.0.1:43102/x",
            "http://localhost:43101/x",
            "http://user@127.0.0.1:43101/x",
            "https://127.0.0.1:43101/x",
            "https://10.0.0.1/x",
        ] {
            assert!(network::configured_origin(&config, url).is_err(), "{url}");
        }
        for origin in [
            "not a URL",
            "http://127.0.0.1:43101/path",
            "http://user@127.0.0.1:43101",
            "http://127.0.0.1:43101?x",
            "http://127.0.0.1:43101#x",
            "*",
        ] {
            assert!(self::config(origin, None).is_err(), "{origin}");
        }
    }

    #[test]
    fn official_override_preserves_registry_identity_and_owner_binding() {
        let url = "http://127.0.0.1:43101/registry.json";
        assert!(config("", Some(url)).is_err());
        let config = config("http://127.0.0.1:43101", Some(url)).unwrap();
        let registry = config.official_registry.unwrap();
        assert_eq!(registry.url, url);
        assert_eq!(registry.registry_id, OFFICIAL_REGISTRY_ID);
        assert_eq!(
            PackageIdentity {
                registry_id: registry.registry_id,
                package_id: "org.openkara.fixture".into()
            }
            .owner_binding(),
            "registry:org.openkara.sources/org.openkara.fixture"
        );
    }

    #[test]
    fn production_environment_is_read_without_global_test_mutation() {
        const CHILD: &str = "OPENKARA_TEST_DEV_REGISTRY_CHILD";
        if let Ok(case) = std::env::var(CHILD) {
            let config = HostConfig::production("unused".into(), "unused".into(), "0.21.0".into());
            assert_eq!(config.configuration_error.is_some(), case == "invalid");
            if case == "trusted" {
                assert_eq!(
                    config.dev_trusted_registry_origins,
                    ["http://127.0.0.1:43101"]
                );
                assert_eq!(
                    config.official_registry.unwrap().url,
                    "http://127.0.0.1:43101/registry.json"
                );
            } else if case == "default" {
                assert!(config.dev_trusted_registry_origins.is_empty());
                assert_eq!(config.official_registry.unwrap().url, OFFICIAL_REGISTRY_URL);
            }
            return;
        }
        for (case, origins, registry) in [
            ("default", "", ""),
            (
                "trusted",
                "http://127.0.0.1:43101",
                "http://127.0.0.1:43101/registry.json",
            ),
            ("invalid", "", "http://127.0.0.1:43101/registry.json"),
            ("invalid", "http://127.0.0.1:43101/path", ""),
        ] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "source_host::dev_registry::tests::production_environment_is_read_without_global_test_mutation"])
                .env(CHILD, case)
                .env("OPENKARA_DEV_TRUSTED_REGISTRY_ORIGINS", origins)
                .env("OPENKARA_DEV_OFFICIAL_REGISTRY_URL", registry)
                .output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
        }
    }

    #[tokio::test]
    async fn dev_registry_install_media_resources_and_redirects_stay_scoped() {
        use super::super::{
            test_support::{fixture_manifest, RegistryFixture},
            SourceHost,
        };
        let root = tempfile::tempdir().unwrap();
        let mut registry = RegistryFixture::on_port(OFFICIAL_REGISTRY_ID, 43103).await;
        let exact = "http://127.0.0.1:43103";
        let mut manifest = fixture_manifest("fixture", "1.0.0");
        manifest.package_id = registry.package_id("fixture");
        manifest.media_origins = vec![exact.into()];
        manifest.resource_origins = vec![exact.into()];
        registry.publish(&[manifest]).await;
        registry
            .server
            .mock("GET", "/media")
            .with_body("media")
            .create_async()
            .await;
        registry
            .server
            .mock("GET", "/escape")
            .with_status(302)
            .with_header("location", "http://127.0.0.1:43104/media")
            .create_async()
            .await;
        let mut config = HostConfig::fixture(root.path().into(), "0.21.0".into());
        config.allow_test_distribution_http = false;
        let default_host = SourceHost::new(config.clone()).await.unwrap();
        assert_eq!(
            default_host
                .add_registry(&registry.url())
                .await
                .unwrap_err()
                .code,
            "invalid_resource"
        );
        drop(default_host);
        configure(&mut config, exact, Some(&registry.url())).unwrap();
        let host = SourceHost::new(config).await.unwrap();
        host.refresh().await.unwrap();
        assert!(host.registries()[0].official);
        host.install_package(
            OFFICIAL_REGISTRY_ID,
            &registry.package_id("fixture"),
            None,
            false,
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            host.description("fixture").unwrap().owner_binding,
            "registry:org.openkara.sources/org.openkara.sources.fixture"
        );
        host.set_enabled("fixture", true, false).await.unwrap();
        let descriptor = |path: &str| ResourceDescriptor {
            url: format!("{exact}/{path}"),
            headers: Default::default(),
            expires_at: None,
        };
        let mut media = host
            .open_media("fixture", &descriptor("media"), None, Cancellation::new())
            .await
            .unwrap();
        assert_eq!(media.chunk().await.unwrap().unwrap(), b"media");
        assert_eq!(
            host.load_resource("fixture", descriptor("media"), Cancellation::new())
                .await
                .unwrap(),
            b"media"
        );
        for url in [
            "http://127.0.0.1:43104/media",
            "http://localhost:43103/media",
            "http://10.0.0.1/media",
            "http://127.0.0.1:43103/escape",
        ] {
            let descriptor = ResourceDescriptor {
                url: url.into(),
                headers: Default::default(),
                expires_at: None,
            };
            assert_eq!(
                host.open_media("fixture", &descriptor, None, Cancellation::new())
                    .await
                    .err()
                    .unwrap()
                    .code,
                "invalid_resource"
            );
            assert_eq!(
                host.load_resource("fixture", descriptor, Cancellation::new())
                    .await
                    .unwrap_err()
                    .code,
                "invalid_resource"
            );
        }
        let mut invalid = HostConfig::fixture(root.path().join("invalid"), "0.21.0".into());
        invalid.configuration_error = Some(network::invalid());
        assert_eq!(
            SourceHost::new(invalid).await.err().unwrap().code,
            "invalid_resource"
        );
    }
}
