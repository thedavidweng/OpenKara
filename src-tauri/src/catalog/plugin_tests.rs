use super::plugin::{normalize_isrc, Track};
use super::types::StreamingResolveOutcome;
use super::*;
use crate::source_host::test_support::{fixture_manifest, RegistryFixture};
use crate::source_host::{HostConfig, SourceHost, SourceManifest};
use serde_json::json;
use std::sync::Arc;

const API_ORIGIN: &str = "https://api.streaming-fixture.test";
const MEDIA_ROOT: &str = "https://raw.githubusercontent.com/thedavidweng/OpenKara/f439d2d94edff292b2f38b10bbe279a2e355e7dc/src-tauri/tests/fixtures/audio/fixture";

#[tokio::test]
async fn protocol_v23_multitrack_and_legacy_resolutions_use_the_real_adapter() {
    let root = tempfile::tempdir().unwrap();
    let mut registry = RegistryFixture::on_port("org.openkara.sources", 43102).await;
    let media_url = "https://media.openkara.test/audio.wav";
    let multitrack = json!({"kind":"multitrack",
        "container":{"format":"kit_mux_v1","url":media_url,"headers":{},"expires_at":null,
            "size_bytes":1000,"duration_ms":2000},
        "stems":[{"id":"accompaniment","entry_id":1,"role":"accompaniment","label":null,
            "file_extension":"ogg","content_type":"audio/ogg","size_bytes":500}]});
    let mut answers = json!({
        "valid":multitrack,
        "media":{"kind":"media","media":{"url":media_url,"headers":{},"expires_at":null,"file_extension":"wav"}},
        "refusal":{"kind":"refusal","refusal":{"reason":"trial_clip","message":"Fixture refusal."}}
    });
    for (id, pointer, invalid) in [
        ("expiry", "/container/expires_at", json!("not-a-timestamp")),
        ("format", "/container/format", json!("zip")),
        ("empty", "/stems", json!([])),
        ("id", "/stems/0/id", json!("Bad ID")),
        ("entry", "/stems/0/entry_id", json!(256)),
        ("role", "/stems/0/role", json!("lead_vocal")),
        ("extension", "/stems/0/file_extension", json!("exe")),
        (
            "undeclared",
            "/container/url",
            json!("https://other.openkara.test/audio"),
        ),
        (
            "http",
            "/container/url",
            json!("http://media.openkara.test/audio"),
        ),
        (
            "private",
            "/container/url",
            json!("https://127.0.0.1/audio"),
        ),
        (
            "header",
            "/container/headers",
            json!({"Authorization":"fixture"}),
        ),
        ("newline", "/container/headers", json!({"Cookie":"a\r\nb"})),
        (
            "duplicates",
            "/container/headers",
            json!({"Cookie":"a","cookie":"b"}),
        ),
    ] {
        let mut value = multitrack.clone();
        *value.pointer_mut(pointer).unwrap() = invalid;
        answers[id] = value;
    }
    let mut permitted = multitrack.clone();
    permitted["container"]["headers"] = json!({"Referer":"https://media.openkara.test/","User-Agent":"Fixture","Cookie":"fixture=1"});
    answers["headers"] = permitted;
    let mut expired = multitrack.clone();
    expired["container"]["expires_at"] = json!("2000-01-01T00:00:00Z");
    answers["expired"] = expired;
    let packages: Vec<_> = (0..=3)
        .map(|minor| {
            let mut manifest = fixture_manifest(&format!("protocol{minor}"), "1.0.0");
            manifest.package_id = registry.package_id(&manifest.source_id);
            manifest.protocol.minor = minor;
            manifest.capabilities = vec!["preview".into(), "import".into()];
            manifest.authentication = json!({"flow":"none"});
            manifest.requires_authentication.clear();
            manifest.media_origins = vec!["https://media.openkara.test".into()];
            let source = crate::source_host::test_support::ENGINE_FIXTURE_SOURCE
                .replace("__MANIFEST__", &serde_json::to_string(&manifest).unwrap())
                .replace(
                    "\"media.resolve\": resolveMedia",
                    &format!("\"media.resolve\": (params) => ({answers})[params.track_id]"),
                );
            (manifest, source)
        })
        .collect();
    registry.publish_sources(&packages).await;
    let mut config = HostConfig::fixture(root.path().into(), "0.21.0".into());
    config.allow_test_distribution_http = false;
    config.dev_trusted_registry_origins = vec!["http://127.0.0.1:43102".into()];
    config.add_fixture_resource(
        media_url.into(),
        vec!["93.184.216.34".parse().unwrap()],
        b"fixture audio".to_vec(),
    );
    let host = SourceHost::new(config).await.unwrap();
    host.add_registry(&registry.url()).await.unwrap();
    for (manifest, _) in &packages {
        host.install_package(
            registry.registry_id(),
            &manifest.package_id,
            None,
            false,
            false,
        )
        .await
        .unwrap();
        host.set_enabled(&manifest.source_id, true, false)
            .await
            .unwrap();
    }
    let path = root.path().to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        for minor in 0..=3 {
            let source = PluginStreamingSource::open(host.clone(), format!("protocol{minor}"), path.clone()).unwrap();
            assert!(matches!(source.preview("media").unwrap(), StreamingPreviewOutcome::Stream(_)));
            let StreamingResolveOutcome::File(file) = source.resolve("media", &NoResolveProgress).unwrap() else { panic!("legacy import") };
            std::fs::remove_file(file.path).unwrap();
            assert!(matches!(source.preview("refusal").unwrap(), StreamingPreviewOutcome::Refusal(_)));
            assert!(matches!(source.resolve("refusal", &NoResolveProgress).unwrap(), StreamingResolveOutcome::Refusal(_)));
            for id in ["valid", "headers", "expired"] {
                let StreamingPreviewOutcome::Multitrack(resolved) = source.preview(id).unwrap() else { panic!("multitrack preview") };
                assert_eq!(resolved.stems[0].entry_id, 1);
                assert_eq!(resolved.container.duration_ms, Some(2000));
                assert_eq!(resolved.container.size_bytes, Some(1000));
                assert!(matches!(source.resolve(id, &NoResolveProgress), Err(CatalogError::SourceFailure { code, .. }) if code == "unsupported_operation"));
            }
            for id in ["expiry", "format", "empty", "id", "entry", "role", "extension", "undeclared", "http", "private", "header", "newline", "duplicates"] {
                assert!(matches!(source.preview(id), Err(CatalogError::SourceFailure { code, .. }) if code == "invalid_resource"), "{id}");
            }
        }
    }).await.unwrap();
}

/// One registry package built from the repo's single-file engine fixture: the
/// web package gets the wider capability set, the plugin package the smaller.
fn workflow_manifest(registry: &RegistryFixture, id: &str, web: bool) -> SourceManifest {
    let mut manifest = fixture_manifest(id, "1.0.0");
    manifest.package_id = registry.package_id(id);
    manifest.name = if web {
        "Official fixture"
    } else {
        "Challenge fixture"
    }
    .into();
    manifest.authentication = if web {
        json!({"flow":"web","sign_in_url":"https://official.openkara.test/login","navigation_origins":["https://official.openkara.test"],"cookie_names":["official_cookie"]})
    } else {
        json!({"flow":"plugin","presentations":["qr","text"]})
    };
    manifest.capabilities = ["playlists", "playlist_tracks", "track_details", "import"]
        .map(str::to_owned)
        .to_vec();
    if web {
        manifest
            .capabilities
            .extend(["search", "liked_tracks", "preview", "lyrics"].map(str::to_owned));
    } else {
        manifest
            .capabilities
            .retain(|capability| capability != "track_details");
    }
    manifest.requires_authentication = [
        "playlists",
        "playlist.tracks",
        "tracks.get",
        "media.resolve",
    ]
    .map(str::to_owned)
    .to_vec();
    if web {
        manifest
            .requires_authentication
            .retain(|method| method != "media.resolve");
    }
    manifest.resource_origins = vec![API_ORIGIN.into()];
    manifest.media_origins = vec!["https://raw.githubusercontent.com".into()];
    manifest
}

fn media_payload(url: &str) -> String {
    json!({"media":{"url":url,"headers":{},"expires_at":null,"content_type":"audio/wav","file_extension":"wav","size_bytes":null,"duration_ms":1000,"bit_rate":null}}).to_string()
}

#[tokio::test]
async fn installed_sources_keep_auth_pages_metadata_and_shared_import_isolated() {
    let directory = tempfile::tempdir().expect("temporary data");
    let mut registry = RegistryFixture::new("test.registry").await;
    registry
        .publish(&[
            workflow_manifest(&registry, "official", true),
            workflow_manifest(&registry, "challenge", false),
        ])
        .await;
    let mut api = mockito::Server::new_async().await;
    for (id, suffix) in [("official", ""), ("challenge", "?source=challenge")] {
        api.mock("GET", format!("/sources/{id}/media/1").as_str())
            .with_header("content-type", "application/json")
            .with_body(media_payload(&format!("{MEDIA_ROOT}.wav{suffix}")))
            .create_async()
            .await;
    }
    let mut config = HostConfig::fixture(directory.path().join("host"), "0.17.0".into());
    config.add_fixture_resource(
        format!("{MEDIA_ROOT}.wav"),
        vec!["93.184.216.34".parse().unwrap()],
        include_bytes!("../../tests/fixtures/audio/fixture.wav").to_vec(),
    );
    let mut second_audio = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(
            &mut second_audio,
            hound::WavSpec {
                channels: 1,
                sample_rate: 8000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for index in 0..8000i16 {
            writer.write_sample(index.wrapping_mul(17)).unwrap();
        }
        writer.finalize().unwrap();
    }
    config.add_fixture_resource(
        format!("{MEDIA_ROOT}.wav?source=challenge"),
        vec!["93.184.216.34".parse().unwrap()],
        second_audio.into_inner(),
    );
    config.add_fixture_upstream(API_ORIGIN.into(), api.url());
    let host = SourceHost::new(config).await.expect("open real host");
    host.add_registry(&registry.url())
        .await
        .expect("add the fixture registry");
    for id in ["official", "challenge"] {
        host.install_package(
            registry.registry_id(),
            &registry.package_id(id),
            None,
            false,
            false,
        )
        .await
        .expect("verified registry install and describe");
        host.set_enabled(id, true, false).await.expect("enable");
    }
    let cache = Arc::new(TrackMetadataCache::default());
    let root = directory.path().to_owned();
    let worker_host = host.clone();
    let metadata = cache.clone();
    let worker_artwork = Arc::new(artwork::ArtworkRegistry::default());
    tauri::async_runtime::spawn_blocking(move || {
        let official=PluginStreamingSource::open(worker_host.clone(),"official".into(),root.clone()).unwrap().with_cache(metadata.clone()).with_artwork(worker_artwork.clone());
        let challenge=PluginStreamingSource::open(worker_host.clone(),"challenge".into(),root.clone()).unwrap().with_cache(metadata.clone());
        assert!(!official.session().unwrap().signed_in);
        assert!(!challenge.session().unwrap().signed_in);
        let public=official.track_page("search",json!({"query":"public","cursor":null})).unwrap();
        assert_eq!(public.tracks[0].remote_track_id,"1");
        // Listings carry an artwork key at once; unreachable artwork fails only when loaded.
        let cover=public.tracks[0].cover_url.clone().expect("the fixture lists artwork");
        assert!(tauri::async_runtime::block_on(artwork::load(&worker_artwork,&worker_host,&root,&cover)).is_none());
        assert!(official.tracks(&["1".into()]).is_err());
        assert_eq!(official.import_tracks(&["1".into()]).unwrap()[0].title,"Official fixture 1");
        assert_eq!(official.lyrics("1").unwrap().as_deref(),Some("[00:01.00]Official fixture 1\n"));
        assert_eq!(official.lyrics("2").unwrap(),None);
        assert!(challenge.lyrics("1").is_err(),"a source without the lyrics capability is never asked");
        let public_media=official.resolve("1",&NoResolveProgress).unwrap();
        match public_media{super::types::StreamingResolveOutcome::File(file)=>std::fs::remove_file(file.path).unwrap(),_=>panic!("accepted public import media")};
        let start=official.request("auth.start",json!({})).unwrap();
        assert_eq!(start["presentation"]["kind"],"web");
        let failed=official.request("auth.complete",json!({"challenge":start["challenge"],"credentials":{"official_cookie":"wrong"}}));
        assert!(failed.is_err());
        assert!(load_credentials(&root,&worker_host.description("official").unwrap().owner_binding).unwrap().is_none());
        let verified=official.request("auth.complete",json!({"challenge":start["challenge"],"credentials":{"official_cookie":"verified-cookie"}})).unwrap();
        assert_eq!(official.save_verified_session(&verified).unwrap().display_name.as_deref(),Some("Official fixture singer"));
        let start=challenge.request("auth.start",json!({})).unwrap();
        assert_eq!(start["presentation"]["kind"],"qr");
        assert_eq!(challenge.request("auth.poll",json!({"challenge":start["challenge"]})).unwrap()["state"],"pending");
        let complete=challenge.request("auth.poll",json!({"challenge":start["challenge"]})).unwrap();
        assert_eq!(challenge.save_verified_session(&complete).unwrap().display_name.as_deref(),Some("Challenge fixture singer"));
        let describe=tauri::async_runtime::block_on(worker_host.request("challenge","describe",json!({}))).unwrap();
        assert_eq!(describe["storage_keys"],json!(["account_id"]),"the fixture keeps its sign-in in the host KV store");
        let stale=tauri::async_runtime::block_on(worker_host.request("challenge","session.restore",json!({"credentials":{"opaque_session":"stale"}}))).unwrap_err();
        assert_eq!(stale.code,"session_expired");
        let describe=tauri::async_runtime::block_on(worker_host.request("challenge","describe",json!({}))).unwrap();
        assert_eq!(describe["session"]["state"],"expired");
        let start=challenge.request("auth.start",json!({"presentation":"text"})).unwrap();
        assert_eq!(start["presentation"]["kind"],"text");
        assert_eq!(challenge.request("auth.poll",json!({"challenge":start["challenge"]})).unwrap()["state"],"pending");
        let complete=challenge.request("auth.poll",json!({"challenge":start["challenge"]})).unwrap();
        assert_eq!(complete["state"],"complete");
        assert!(challenge.save_verified_session(&complete).unwrap().signed_in);
        tauri::async_runtime::block_on(worker_host.set_enabled("challenge",false,false)).unwrap();
        tauri::async_runtime::block_on(worker_host.set_enabled("challenge",true,false)).unwrap();
        let describe=tauri::async_runtime::block_on(worker_host.request("challenge","describe",json!({}))).unwrap();
        assert_eq!(describe["session"]["state"],"signed_out","a fresh engine starts signed out");
        assert_eq!(describe["storage_keys"],json!(["account_id"]),"the KV store survives an engine restart");
        assert!(challenge.session().unwrap().signed_in,"the adapter restores the stored session");
        let first=official.playlist_tracks_page("42",None).unwrap();
        let other=challenge.playlist_tracks_page("42",None).unwrap();
        assert_eq!(first.tracks[0].remote_track_id,other.tracks[0].remote_track_id);
        assert_ne!(first.tracks[0].title,other.tracks[0].title);
        assert!(official.session().unwrap().signed_in);
        assert!(challenge.playlist_tracks_page("42",first.next_cursor.as_deref()).is_err());
        let second=official.playlist_tracks_page("42",first.next_cursor.as_deref()).unwrap();
        assert_eq!(second.tracks[0].remote_track_id,"2");
        assert_eq!(second.tracks[1].remote_track_id,"3");
        assert_eq!(second.tracks[0].refusal.as_ref().unwrap().reason,ImportRefusalReason::TrialClip);
        assert!(challenge.search("public").is_err());
        assert!(official.tracks(&["missing".into()]).is_err());
        assert_eq!(metadata.get("official","1").unwrap().artist,"Official fixture artist");
        assert_eq!(metadata.get("challenge","1").unwrap().artist,"Challenge fixture artist");
        match official.resolve("2",&NoResolveProgress).unwrap(){super::types::StreamingResolveOutcome::Refusal(refusal)=>assert_eq!(refusal.reason,ImportRefusalReason::TrialClip),_=>panic!("accepted refused media")};
        let preview=match official.preview("1").unwrap(){StreamingPreviewOutcome::Stream(resolved)=>resolved,_=>panic!("accepted preview")};
        let preview_lease=worker_host.acquire_work("official",crate::source_host::WorkKind::Preview).unwrap();
        tauri::async_runtime::block_on(async {
            let mut response=worker_host.open_media("official",&preview.descriptor,Some((0,Some(43))),preview_lease.cancellation()).await.unwrap();
            assert_eq!(response.status,206);
            assert_eq!(response.chunk().await.unwrap().unwrap(),include_bytes!("../../tests/fixtures/audio/fixture.wav")[0..44]);
            assert!(worker_host.set_enabled("official",false,false).await.is_err());
        });
        drop(preview_lease);
        assert!(challenge.preview("1").is_err());
        let library=crate::library_root::LibraryRoot::create(&root.join("library")).unwrap();
        let mut connection=rusqlite::Connection::open_in_memory().unwrap();
        crate::cache::apply_migrations(&connection).unwrap();
        for source in [&official,&challenge] {
            let tracks=source.import_tracks(&["1".into()]).unwrap();
            let progress=run_streaming_import(&mut connection,&library,source,StreamingImportRequest{source_id:source.source_id().into(),items:items_from_tracks(&tracks),playlist:None}, |_|LibraryDecisionAction::Cancel).unwrap();
            assert_eq!(progress.imported_song_ids.len(),1);
            assert_eq!(progress.source_id,source.source_id());
        }
        let first=lookup_song_hash(&connection,&StreamingTrackIdentity{source:"official".into(),remote_track_id:"1".into()}).unwrap().unwrap();
        let second=lookup_song_hash(&connection,&StreamingTrackIdentity{source:"challenge".into(),remote_track_id:"1".into()}).unwrap().unwrap();
        assert_ne!(first,second);
        let lease=worker_host.acquire_work("official",crate::source_host::WorkKind::Import).unwrap();
        assert!(tauri::async_runtime::block_on(worker_host.set_enabled("official",false,false)).is_err());
        assert!(worker_host.snapshot("official").unwrap().enabled);
        drop(lease);
        tauri::async_runtime::block_on(worker_host.set_enabled("official",false,false)).unwrap();
        let official_owner=worker_host.description("official").unwrap().owner_binding;
        assert!(load_credentials(&root,&official_owner).unwrap().is_some());
        tauri::async_runtime::block_on(worker_host.uninstall("official",false)).unwrap();
        assert_eq!(lookup_song_hash(&connection,&StreamingTrackIdentity{source:"official".into(),remote_track_id:"1".into()}).unwrap().as_deref(),Some(first.as_str()));
        assert_eq!(lookup_song_hash(&connection,&StreamingTrackIdentity{source:"challenge".into(),remote_track_id:"1".into()}).unwrap().as_deref(),Some(second.as_str()));
        assert!(load_credentials(&root,"other-owner/package").unwrap().is_none());
        challenge.sign_out().unwrap();
        assert!(load_credentials(&root,&official_owner).unwrap().is_some());
        assert!(!challenge.session().unwrap().signed_in);
        let describe=tauri::async_runtime::block_on(worker_host.request("challenge","describe",json!({}))).unwrap();
        assert_eq!(describe["storage_keys"],json!([]),"sign-out clears the fixture KV entry");
    }).await.unwrap();
    assert!(host.snapshot("challenge").unwrap().enabled);
    assert!(cache.get("challenge", "1").is_some());
}

fn parsed_isrc(isrc: serde_json::Value) -> Option<String> {
    let mut track = json!({"id":"1","title":"t","artists":["a"],"album":null,"duration_ms":null,"artwork":null,"refusal":null});
    if !isrc.is_null() {
        track["isrc"] = isrc;
    }
    let track: Track = serde_json::from_value(track).expect("track parses");
    track.isrc.and_then(|isrc| normalize_isrc(&isrc))
}

#[test]
fn isrc_is_normalized_and_invalid_values_are_dropped() {
    assert_eq!(
        parsed_isrc(json!(" us-rc1 7607839 ")).as_deref(),
        Some("USRC17607839")
    );
    assert_eq!(parsed_isrc(json!("USRC1760783")), None);
    assert_eq!(parsed_isrc(json!("1SRC17607839")), None);
    assert_eq!(parsed_isrc(json!("USRC1760783X")), None);
    assert_eq!(parsed_isrc(serde_json::Value::Null), None);
}
