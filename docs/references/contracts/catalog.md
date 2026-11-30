# Catalog Contract

The source boundary is specified in [Streaming Source protocol 2.3](streaming-source-protocol.md). Production source discovery uses the host registry. Developer mocks are UI-only fixtures and never replace production discovery or process execution.

## Identity and lifecycle

`OnlineSourceId` is an open string. Source ids use safe lowercase ASCII. The native `list_online_sources()` registry contains only YouTube. `set_online_source_enabled(source_id, enabled)` changes its `AppSettings.youtube_source_enabled` flag. Streaming Sources use independent lifecycle commands, not AppSettings flags.

`SourceSnapshot` contains `source_id`, host-derived `owner_binding`, nullable `registry_id` and `package_id` (the registry identity of a registry package), `name`, `description`, `license`, nullable `installed_version`, `available_version`, `staged_version`, `pinned_version`, `enabled`, `loaded`, `running`, `state`, nullable `progress`, nullable `last_error`, `active_work`, and nullable `manifest`.

`state` is `not_installed`, `installing`, `ready`, `disabled`, `update_required`, `unavailable`, `waiting_for_idle`, or `cancelling`. Installation, enablement, runtime readiness and sign-in are separate states. `progress` contains `phase`, `completed`, and nullable `total`. `last_error` is `{code,message,retryable}`. Active work contains numeric `id`, `kind` (`authentication`, `preview`, or `import`), and `cancelling`.

`SourceManifest` contains `manifest_version`, `source_id`, `package_id`, `publisher`, `version`, `minimum_host_version`, `protocol: {majors:number[],minor:number}`, `runtime: {kind:string,major:number}`, `entry`, `name`, `description`, `license`, string arrays `capabilities`, `requires_authentication`, `resource_origins`, `media_origins`, and the protocol-defined `authentication` value.

| Command                                                                                       | Result                 |
| --------------------------------------------------------------------------------------------- | ---------------------- |
| `streaming_sources_supported()`                                                               | `bool`                 |
| `list_streaming_sources()`                                                                    | `SourceSnapshot[]`     |
| `refresh_streaming_sources()`                                                                 | `SourceSnapshot[]`     |
| `install_streaming_source(source_id, version=null, consent=false)`                            | `SourceSnapshot`       |
| `cancel_streaming_source_install(source_id)`                                                  | void                   |
| `set_streaming_source_enabled(source_id, enabled, stop_work=false)`                           | `SourceSnapshot`       |
| `uninstall_streaming_source(source_id, stop_work=false, remove_credentials)`                  | `SourceSnapshot`       |
| `pin_streaming_source(source_id, version=null)`                                               | `SourceSnapshot`       |
| `add_source_registry(url)`                                                                    | `RegistryStatus`       |
| `remove_source_registry(registry_id)`                                                         | void                   |
| `list_source_registries()`                                                                    | `RegistryStatus[]`     |
| `take_source_registry_links()`                                                                | `SourceRegistryLink[]` |
| `list_source_market()`                                                                        | `MarketPackage[]`      |
| `install_market_package(registry_id, package_id, version=null, consent=false, replace=false)` | `SourceSnapshot`       |
| `get_source_replacement_notice()`                                                             | `RetiredSource[]`      |
| `dismiss_source_replacement_notice()`                                                         | void                   |

`streaming_sources_supported()` returns `false` in a build without the `streaming-sources` feature (see the [build feature](source-host.md#build-feature)). That build registers no other Streaming Source command and emits no Streaming Source event.

`RegistryStatus` contains `url`, `registry_id`, `display_name`, `homepage`, nullable `refreshed_at` (Unix milliseconds of the last successful fetch), nullable `last_error`, and `official`. The official registry is always listed first; `remove_source_registry` refuses it with `invalid_registry`. Removing a registry removes its packages from the market; installed packages keep working but cannot update. `MarketPackage` contains `registry_id`, `package_id`, `source_id`, `name`, `description`, `license`, `versions` (`version`, `size`, `resource_origins`, `media_origins`, `capabilities`), nullable `installed` (`version`, `pinned_version`), nullable `update` (`version`, `added_origins`, `added_capabilities`, `requires_consent`), nullable `installable_version` (the newest version this host can install), and nullable `required_host_version` (when no version is installable, the lowest host version that can run a version with a supported protocol major). An install or update that adds origins or capabilities fails with `consent_required` until retried with `consent=true`; one that only removes them does not. Installing a package whose source id another package holds fails with `source_id_taken` until retried with `replace=true`; a confirmed replacement removes the previous package only after the new one is downloaded, verified, and passes its describe check, and its saved session never carries over.

On launch the host retires installs that ran on the removed Node runtime. A retired source keeps its snapshot with state `update_required`, null `installed_version` and `available_version`, and `last_error.code` `replacement_required`; install and retry return that code. The application deletes its saved session and the Node runtime and package files, and keeps library songs, Streaming Track Identities and Playlist Origin Stamps. Installing a registry package with the same source id replaces it; nothing carries over and the user signs in again. `get_source_replacement_notice()` returns each retired source as `RetiredSource` (`source_id`, `name`, `version`) until `dismiss_source_replacement_notice()` hides the notice for good.

Disable and uninstall refuse active work unless `stop_work` is explicit. A stop cancels source-bound work and waits for it to stop before removing resources. Uninstall requires an explicit credential-retention choice. A failed refresh remains visible and does not erase prior snapshots. `streaming-source-status` carries the changed `SourceSnapshot`.

## Source Registry links

The `openkara` URL scheme is registered through the Tauri deep-link plugin:
the macOS bundle declares it in `CFBundleURLTypes`, the Windows installer and
Linux packages register `x-scheme-handler/openkara`, the Flatpak desktop file
lists the same MIME type, and an AppImage registers itself at launch. A second
launch carrying a link hands it to the running instance.

A registry website links to
`openkara://add-registry?url=<percent-encoded registry URL>`. The link
accepts exactly one `url` query parameter, no other parameters, path,
fragment, port, or user information, and at most 4096 characters. The
registry URL must be an absolute HTTPS URL with a host and without user
information. The host never adds a registry from a link.

The host queues each received `openkara://` link (the newest eight) and emits
`source-registry-link` with a null payload to the main window.
`take_source_registry_links()` drains the queue and returns
`SourceRegistryLink[]`, oldest first: `{kind:'add_registry',url}` with the
normalized registry URL, or `{kind:'invalid',link}` with the first 256
characters of the refused link. The frontend drains the queue when its runtime
starts, which covers a link that launched the app, and on every event. It
acts on the newest entry: Settings opens, and an add request opens the same
add confirmation as a pasted URL; an invalid link shows an alert in Source
Registries and opens no confirmation.

## Authentication

`get_streaming_session(source_id)` returns `{source_id,signed_in,display_name,expired}` after plugin session verification, not a storage-presence guess. `sign_out_streaming_source(source_id,stop_work=false)` clears that source's saved session and returns the same shape. Sign-out requires explicit stop consent when source work is active.

`open_streaming_sign_in(source_id)` returns `AuthChallenge`: `{source_id,challenge,expires_at,poll_after_ms,presentation}`. `poll_after_ms` is nullable. Presentation is `{kind:'web'}`, `{kind:'qr',content,text}`, or `{kind:'text',text}`.

`poll_streaming_sign_in(source_id,challenge)` returns `{state,poll_after_ms?,session?}`. State is `pending`, `complete`, `expired`, or `cancelled`. `cancel_streaming_sign_in(source_id,challenge)` stops that challenge. Challenges belong to one source.

Web sign-in uses host-controlled windows and declared cookie capture. Credentials never cross frontend IPC. `streaming-sign-in-complete` carries the verified session. `streaming-sign-in-error` carries `{source_id,challenge,error}` without credentials. A consumer ignores errors from an earlier challenge. Cancellation compares and removes only the originating challenge. Polling can also observe completion.

## Catalog pages and resources

`StreamingTrack` contains `source_id`, `remote_track_id`, `title`, `artist`, nullable `album`, `duration_ms`, `refusal`, `library_song_id`, `cover_url`, and nullable `isrc` (normalized, 12 characters). `cover_url` is a host artwork key, not a URL: a listing returns as soon as its source answers, and the webview loads each image through the `source-art` protocol, which serves the on-disk cache or downloads the artwork with `load_resource` under the source's resource origins. Descriptor headers stay in the host. The frontend must not append upstream image-resize parameters or infer provider origins.

`StreamingTrackListing` is `{tracks:StreamingTrack[],next_cursor:string|null}`. `StreamingPlaylistSummary` contains `source_id`, `remote_id`, `name`, nullable `track_count`, and nullable `cover_url`. `StreamingPlaylistListing` is `{items:StreamingPlaylistSummary[],next_cursor:string|null}`. `StreamingPlaylistDetail` contains `source_id`, `remote_id`, `name`, `tracks`, nullable `cover_url`, `description`, `track_count`, `creator`, `updated_at_ms`, and `next_cursor`.

| Command                                                            | Result                     |
| ------------------------------------------------------------------ | -------------------------- |
| `list_streaming_liked_tracks(source_id,cursor=null)`               | `StreamingTrackListing`    |
| `search_streaming_source(source_id,query,cursor=null)`             | `StreamingTrackListing`    |
| `list_streaming_playlists(source_id,cursor=null)`                  | `StreamingPlaylistListing` |
| `get_streaming_playlist(source_id,remote_playlist_id,cursor=null)` | `StreamingPlaylistDetail`  |
| `get_streaming_tracks(source_id,remote_track_ids)`                 | `StreamingTrack[]`         |

Cursors are opaque and bound to the source and listing. A null next cursor ends pagination. Remote ids can collide across sources; identity is always `(source_id,remote_id)`.

## Import and preview

The Rust adapter accepts single-stream `media` and `refusal` results from
all protocol 2.x sources. Protocol minor 3 adds `multitrack` for preview
only. The internal `StreamingPreviewOutcome::Multitrack` retains the
validated `kit_mux_v1` container and 1 to 8 stem specifications. These
descriptors do not cross Tauri IPC or change track listing payloads.
The [source protocol](streaming-source-protocol.md#multitrack-preview)
defines the schema and validation rules. Malformed multitrack data returns
`invalid_resource`. Import rejects multitrack with `unsupported_operation`
before any download or library write.

Development registry overrides do not change catalog identity. The
[source host](source-host.md#development-registry-overrides) defines their
exact-origin policy and official registry owner binding.

`start_streaming_import(source_id,remote_track_ids,remote_playlist_id,job_id)` and `continue_streaming_import(action)` return `StreamingImportProgress`. The caller creates a unique `job_id` and stores the source/job pair before invoking start. All subsequent progress must match both identifiers, including the first event while start remains pending. `remote_playlist_id` is nullable. `cancel_streaming_import()` cancels the global job. `get_streaming_import_status()` returns its latest `StreamingImportJobSnapshot` or null. One global job runs at a time; its source cannot change when selection changes.

Progress, job snapshots and `streaming-import-progress` events all contain `source_id`. Progress contains `status` (`awaiting_decision` or `completed`), `imported_song_ids`, `failed`, nullable `playlist_id`, and nullable `conflict`. Job snapshots contain `job_id`, `phase` (`running`, `awaiting_decision`, `completed`), `completed`, `total`, and `tracks`. Events contain `job_id`, `remote_track_id`, `title`, `artist`, `state`, `completed`, and `total`.

`streaming-import-complete` carries `{source_id,job_id,progress:StreamingImportProgress}` for terminal outcomes, including cancellation of a parked decision and source revocation. The global consumer must match both identifiers, clear the pending conflict, and finish the import run even when another source or view is active. A late event from another source or job must not change the current import.

Track states are `queued`, `downloading` (optional percent), `importing`, `imported` (song_id), `skipped` (refusal), or `failed` (reason). Failure reasons are `refusal`, `cancelled`, and `import_failed`. Refusal reasons are `no_play_rights`, `trial_clip`, `empty_url`, and `unavailable`. Protocol `no_media` maps to `empty_url`. A refusal never substitutes another source. Successful imports become ordinary library songs. Playlist origin and track identity include the source id. Conflict actions are `keep`, `replace`, `apply_keep`, `apply_replace`, or `cancel`.

## Playable Match

A track that its source refuses with `empty_url` can be imported from another installed Streaming Source. The user confirms every match. See [ADR 0048](../../adr/0048-match-a-playable-version-on-another-source-with-user-confirmation.md).

| Command                                                                                    | Result            |
| ------------------------------------------------------------------------------------------ | ----------------- |
| `find_playable_matches(source_id,remote_track_id)`                                         | `PlayableMatches` |
| `remember_playable_match(source_id,remote_track_id,match_source_id,match_remote_track_id)` | void              |
| `streaming_playlist_library_id(source_id,remote_playlist_id)`                              | `string \| null`  |

`PlayableMatches` is `{remembered:{source_id,remote_track_id}|null,candidates:StreamingTrack[]}`. The original track metadata comes from the source track cache. A track that is not cached fails with `streaming_source_not_found`; the caller reloads the source listing.

When a remembered match exists and its source is ready and allowed to import, `remembered` is set and `candidates` is empty. Otherwise the host searches every other ready source that can search with the query `<title> <first artist>`. It reads the first page only and runs the searches in parallel. A source that fails or needs a sign-in the user has not done is skipped. `candidates` holds at most 10 tracks, best first, with `library_song_id` filled.

The host drops refused candidates and candidates from the original source. A candidate with a known duration more than 3000 ms from the original is dropped unless the ISRC is the same. The remaining candidates rank by tier: same ISRC, exact title and artist, then similar title with overlapping artists. A candidate whose title carries a version mark that the original lacks, or the reverse, ranks below all other candidates. Version marks are live, remix, instrumental, karaoke, and acoustic. Ties break on the smaller duration difference, then on search order.

`remember_playable_match` stores the pair. The caller then imports the candidate with `start_streaming_import` on the candidate source. The library song gets the candidate's Streaming Track Identity and no Playlist Origin Stamp. Listings of the original source show the remembered match's library song as `library_song_id`.

`streaming_playlist_library_id` is read-only. It returns the id of the OpenKara Playlist that carries the Playlist Origin Stamp of the Streaming Playlist, or `null`.

### Playlist-wide matching

The Streaming Playlist view offers "Find playable versions" for the loaded tracks that can be matched. The host runs `find_playable_matches` for each of them, 3 at a time. The user reviews one choice per track in a dialog: a candidate, the remembered match, or "Skip". For each chosen pair the host calls `remember_playable_match`. It then runs one Streaming Import per candidate source, one after the other, with no playlist argument. A matched import writes no Playlist Origin Stamp.

When the user keeps "Add them to a playlist" on, the host adds songs after the last import. If `streaming_playlist_library_id` returns a Playlist, the host appends the matched songs that it does not hold yet. Otherwise the host creates a Playlist with the name of the Streaming Playlist. It holds every loaded track that has a library song, in the order of the Streaming Playlist. The host does not stamp that Playlist. Tracks that stay unmatched are listed in the dialog.

Online Preview queue ids are `stream:${source_id}:${encodeURIComponent(remote_id)}`. Metadata maps use the complete canonical id. Preview ids are not library songs and do not gain library lyrics, stems, or history. Host lyric lookup uses source-bound metadata. Preview work belongs to its source and must stop before source removal.

`resolve_video_source_url(source_id,url)` returns `VideoQueueItem[]` for native YouTube links. Video queue ids retain `yt:`. It does not use YouTube `/player` stream URLs. `get_reveal_targets(song_id)` returns `song_file` and `stems` targets, each `{available,path}`. `reveal_in_folder(path)` opens an existing target in the system file manager.

## Browser and Settings UI

Navigation uses installed source snapshots, not a fixed brand list. Settings
keeps discovery, installation, enablement, runtime readiness, and verified
authentication separate. The built-in YouTube preference controls only the
native Video Source. A failed source refresh keeps existing snapshots usable.
The local-library view is separate from the active source id. A valid source
id such as `library` does not alias local-library navigation.

Preferences shows one page at a time from a section nav. The Online Sources
page has the YouTube preference and a Streaming Sources area with an
Installed tab and a Discover tab; Discover holds the market and a Registries
disclosure. An installed row shows its status, an update, open or sign-in, and
enable or disable action, and keeps origins, pin, sign-out and uninstall under
Details. Settings never hosts the sign-in challenge: Open and Sign in close
Preferences and select the source's browser view. Any sidebar navigation
closes Preferences.

Settings lists the added Source Registries with their last fetch error and
offers add and remove. Adding a registry, whether by a pasted URL or by an
`openkara://add-registry` link, first shows a confirmation that names the URL
and states that the registry is maintained outside OpenKara. The
refusal of a registry id conflict (`invalid_registry`) stays visible. Removing
a registry explains that installed sources keep working but cannot update.
The market lists each package with its registry, package id, source id,
license, versions, capabilities, and declared origins. Install confirms the
declared origins and capabilities first; after a successful first install the
frontend enables the source with `set_streaming_source_enabled`, because the
confirmation is the user's consent to run it. An update whose entry carries
`requires_consent` opens a review that names `added_origins` and
`added_capabilities` before the update runs with consent. Installing a package
whose source id another installed package holds opens a replacement
confirmation before it retries with `replace`; the confirmation states that
the previous package's saved credentials are removed and the new package
installs disabled. A pinned install shows its pin and no update offer. An
installed source whose registry is no longer added states that it keeps
working without updates. Install errors show the backend message, which names
each failed download URL.

The frontend calls `streaming_sources_supported()` once when its runtime
starts. Only after it returns `true` does the frontend subscribe to Streaming
Source events, call other Streaming Source commands, and drain registry links.
When it returns `false`, Settings keeps the YouTube preference and states
that the build does not include Streaming Sources in place of source
management, registries, and the market. The main view then shows no
replacement notice, and navigation lists no Streaming Source.

While `get_source_replacement_notice()` returns retired sources, the main view
shows a one-time notice that names them and tells the user to add a Source
Registry, install the replacement, and sign in again. It offers a Settings
shortcut and a dismiss action that calls `dismiss_source_replacement_notice()`.

The browser shows liked tracks for `liked_tracks`, search for `search`, and
playlists only when both `playlists` and `playlist_tracks` are declared. Import
and preview controls require their own capabilities. A library-song mapping
takes precedence over Online Preview. Authentication gates only methods named
by `requires_authentication`; public methods remain available without sign-in.

Each source owns its session, query, cursors, loaded pages, selection, errors,
and request generations. Delayed results update the source that started the
request. Navigation does not cancel an import or move its task subscriptions.
The import bar and Library Decision dialog remain available outside a source
browser. Import events must match both source and caller-created job id.

`streaming-import-complete` carries `{source_id,job_id,progress}` after a running
or paused import reaches its terminal result. Runtime subscriptions consume it
outside navigation and clear the matching Library Decision. Cancellation from
revocation settles a paused conflict before the work lease is released. A late
Keep or Replace decision cannot override completed cancellation.

Import uses metadata already returned by that source before it requests optional
track details. A public import does not gain a sign-in requirement from an
optional protected detail method. Missing requested track details fail explicitly;
the host does not report omitted identities as imported. Failed or rejected
artwork remains unavailable artwork after host validation, not a failed track.
A newly imported or replaced song takes the source's title and artist, and the
source's artwork when its file embeds none.

Official-page completion retains the source/challenge terminal result for polling
after the host closes its window and releases active work. New sign-in and
sign-out clear the retained result.

Load More forwards the exact opaque cursor. Playlist import starts the global
source-bound backend job before it follows playlist cursors. Preparation holds
the actual import work lease and supports cancellation outside navigation.
An empty track selection with a playlist id means the complete playlist;
the backend enumerates its pages and reports track progress through the shared
job. The browser never requests pages by a provider-specific id batch size.
Artwork paths use the host asset protocol without CDN rewrites. Artwork loads
observe the same work cancellation token as import preparation.

Tabs support Arrow Left, Arrow Right, Home, and End with a roving tabindex.
The Find shortcut focuses the supported search field. Track rows retain Enter
playback, selection, select-all, shift-range selection, refusal explanations,
and local-song preference. Loading failures provide a retry action and do not
present a failed request as an empty collection.

Authentication renders plugin text as text. QR content is encoded locally as
an SVG QR code, not loaded as plugin HTML, SVG, or a remote image. Polling and
cancellation stay bound to the source challenge. Disable, sign-out, and
uninstall explain active source work and require explicit consent to stop it.
Uninstall also requires an explicit keep-or-remove credential choice; neither
choice removes local songs or playlists.
