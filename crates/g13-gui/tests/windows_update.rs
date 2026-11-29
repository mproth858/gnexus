#![cfg(windows)]

use std::{env, fs, time::Duration};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::UpdaterExt;

/// Release acceptance test. Run against a staged feed or the actual GitHub
/// release; only downloads and verifies, with no device runtime or installer.
#[test]
#[ignore = "requires a signed release and GNEXUS_UPDATE_INSTALLER"]
fn verify_windows_release() {
    let release = env!("CARGO_PKG_VERSION");
    let bytes =
        fs::read(env::var("GNEXUS_UPDATE_INSTALLER").expect("expected setup path")).unwrap();
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.windows.conf.json")).unwrap();
    tauri::async_runtime::block_on(async {
        for current in ["0.0.0", release] {
            let mut ctx = mock_context(noop_assets());
            ctx.config_mut().plugins = serde_json::from_value(config["plugins"].clone()).unwrap();
            ctx.package_info_mut().version = current.parse().unwrap();
            let app = mock_builder()
                .plugin(tauri_plugin_updater::Builder::new().build())
                .build(ctx)
                .unwrap();
            let mut builder = app.updater_builder().timeout(Duration::from_secs(60));
            if let Ok(endpoint) = env::var("GNEXUS_UPDATE_TEST_FEED") {
                builder = builder.endpoints(vec![endpoint.parse().unwrap()]).unwrap();
            }
            let update = builder.build().unwrap().check().await.unwrap();
            if current == release {
                assert!(update.is_none(), "the installed version should be current");
                continue;
            }
            let mut update = update.expect("an older app should see this release");
            assert_eq!(update.version, release);
            assert!(
                update.download(|_, _| {}, || {}).await.unwrap() == bytes,
                "download differs from local installer"
            );
            // A genuine older binary and signature must not authorize a
            // different version announced by the feed.
            update.version = "99.0.0".into();
            assert!(matches!(
                update.download(|_, _| {}, || {}).await,
                Err(tauri_plugin_updater::Error::SignedVersionMismatch { .. })
            ));
        }
    });
}
