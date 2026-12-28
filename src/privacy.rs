//! Zero-telemetry Gecko profile policy for Cross.
//! Every pref below is written into the Gecko profile's `user.js` on each
//! engine launch, so a fresh or reused profile starts locked down.
//! Locked here means set via `user_pref` on every launch. Cross does not ship
//! install-dir `policies.json` (would need Program Files writes); prefs are the
//! enforced layer and are rewritten on every launch.
//! Pref sources: installed Firefox 162 defaults (`greprefs.js`/`firefox.js`)
//! plus Brave-style strict tracking/fingerprint blocking.

use std::path::Path;

/// Write the policy plus profile extras to both `user.js` and `prefs.js`.
pub fn write_profile_files(dir: &Path, extra_user_js: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let policy = format!("{ZERO_TELEMETRY_USER_JS}{extra_user_js}");
    std::fs::write(dir.join("user.js"), &policy)?;
    std::fs::write(dir.join("prefs.js"), &policy)
}

/// Prefs written to `user.js` (and `prefs.js`) of every engine profile on launch.
pub const ZERO_TELEMETRY_USER_JS: &str = r#"
// ==== Zero-telemetry: disable every Mozilla ping/reporting channel ====
user_pref("toolkit.telemetry.enabled", false);
user_pref("toolkit.telemetry.unified", false);
user_pref("toolkit.telemetry.server", "data:,");
user_pref("toolkit.telemetry.archive.enabled", false);
user_pref("toolkit.telemetry.shutdownPingSender.enabled", false);
user_pref("toolkit.telemetry.firstShutdownPing.enabled", false);
user_pref("toolkit.telemetry.newProfilePing.enabled", false);
user_pref("toolkit.telemetry.bhrPing.enabled", false);
user_pref("toolkit.telemetry.updatePing.enabled", false);
user_pref("telemetry.fog.init_on_shutdown", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("browser.ping-centre.telemetry", false);
user_pref("browser.newtabpage.activity-stream.telemetry", false);
user_pref("browser.newtabpage.activity-stream.feeds.telemetry", false);
user_pref("browser.newtabpage.activity-stream.feeds.section.topstories", false);
user_pref("browser.newtabpage.activity-stream.showSponsored", false);
user_pref("browser.newtabpage.activity-stream.showSponsoredTopSites", false);
user_pref("browser.search.serpEventTelemetryCategorization.enabled", false);
user_pref("dom.security.unexpected_system_load_telemetry_enabled", false);
user_pref("network.trr.confirmation_telemetry_enabled", false);
user_pref("security.certerrors.recordEventTelemetry", false);
user_pref("security.protectionspopup.recordEventTelemetry", false);
user_pref("privacy.trackingprotection.origin_telemetry.enabled", false);
user_pref("browser.tabs.crashReporting.sendReport", false);
user_pref("browser.crashReports.unsubmittedCheck.autoSubmit2", false);
user_pref("app.normandy.api_url", "");
user_pref("app.normandy.enabled", false);
user_pref("app.shield.optoutstudies.enabled", false);
user_pref("browser.attribution.enabled", false);
user_pref("browser.discovery.enabled", false);
user_pref("browser.topsites.contile.enabled", false);
user_pref("browser.partners.bookmarks.useShortcuts", false);
user_pref("extensions.getAddons.showPane", false);
user_pref("browser.urlbar.suggest.quicksuggest.nonsponsored", false);
user_pref("browser.urlbar.suggest.quicksuggest.sponsored", false);
user_pref("browser.urlbar.quicksuggest.enabled", false);
user_pref("toolkit.coverage.endpoint.base", "");
user_pref("toolkit.coverage.opt-out", true);
user_pref("breakpad.reportURL", "");
user_pref("browser.newtabpage.activity-stream.telemetry.structuredIngestion.endpoint", "");

// ==== Disable update / add-on / GMP / list phone-home endpoints ====
user_pref("app.update.enabled", false);
user_pref("app.update.auto", false);
user_pref("app.update.url", "");
user_pref("app.update.background.enabled", false);
user_pref("app.update.background.scheduling.enabled", false);
user_pref("app.update.background.interval", 31536000);
user_pref("app.update.background.allowUpdatesForUnelevatedInstallations", false);
user_pref("app.update.service.enabled", false);
user_pref("app.update.staging.enabled", false);
user_pref("app.update.BITS.enabled", false);
user_pref("app.update.langpack.enabled", false);
user_pref("app.update.checkInstallTime", false);
// RemoteAgent is always running (BiDi), so this fully disables the update service.
user_pref("app.update.disabledForTesting", true);
user_pref("extensions.update.enabled", false);
user_pref("extensions.update.autoUpdateDefault", false);
user_pref("extensions.update.url", "");
user_pref("extensions.update.background.url", "");
user_pref("extensions.systemAddon.update.enabled", false);
user_pref("extensions.systemAddon.update.url", "");
user_pref("extensions.getAddons.cache.enabled", false);
user_pref("extensions.blocklist.enabled", false);
user_pref("extensions.blocklist.softblock.enabled", false);
user_pref("extensions.blocklist.detailsURL", "");
user_pref("extensions.blocklist.itemURL", "");
user_pref("extensions.blocklist.addonItemURL", "");
user_pref("media.gmp-manager.url", "");
user_pref("media.gmp-manager.url.override", "");
user_pref("media.gmp-manager.updateEnabled", false);
user_pref("media.gmp-manager.chromium-update-url", "");
user_pref("media.gmp-widevinecdm.allow-chromium-update", false);
user_pref("media.gmp-widevinecdm.force-chromium-update", false);
user_pref("browser.search.update", false);
user_pref("browser.region.update.enabled", false);
user_pref("browser.region.network.url", "");
user_pref("browser.safebrowsing.provider.google.updateURL", "");
user_pref("browser.safebrowsing.provider.google.gethashURL", "");
user_pref("browser.safebrowsing.provider.google4.updateURL", "");
user_pref("browser.safebrowsing.provider.google4.gethashURL", "");
user_pref("browser.safebrowsing.provider.google4.dataSharing.enabled", false);
user_pref("browser.safebrowsing.provider.google4.dataSharingURL", "");
user_pref("browser.safebrowsing.provider.google5.enabled", false);
user_pref("browser.safebrowsing.provider.google5.updateURL", "");
user_pref("browser.safebrowsing.provider.google5.gethashURL", "");
user_pref("browser.safebrowsing.provider.mozilla.updateURL", "");
user_pref("browser.safebrowsing.provider.mozilla.gethashURL", "");
user_pref("browser.safebrowsing.reportPhishURL", "");
user_pref("services.settings.poll_interval", 31536000);
user_pref("browser.newtabpage.activity-stream.unifiedAds.endpoint", "");
user_pref("browser.newtabpage.activity-stream.unifiedAds.tiles.enabled", false);
user_pref("browser.newtabpage.activity-stream.unifiedAds.spocs.enabled", false);
user_pref("browser.newtabpage.activity-stream.unifiedAds.adsFeed.enabled", false);

// ==== Brave-style privacy defaults ====
user_pref("privacy.trackingprotection.enabled", true);
user_pref("privacy.trackingprotection.socialtracking.enabled", true);
user_pref("privacy.trackingprotection.cryptomining.enabled", true);
user_pref("privacy.trackingprotection.fingerprinting.enabled", true);
user_pref("network.cookie.cookieBehavior", 5);
user_pref("browser.contentblocking.category", "strict");
user_pref("browser.safebrowsing.malware.enabled", true);
user_pref("browser.safebrowsing.phishing.enabled", true);
user_pref("dom.security.https_only_mode", true);
user_pref("browser.ml.enable", false);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_telemetry_prefs_lock_all_reporting_channels() {
        let required = [
            "toolkit.telemetry.enabled\", false",
            "toolkit.telemetry.unified\", false",
            "toolkit.telemetry.server\", \"data:,\"",
            "toolkit.telemetry.archive.enabled\", false",
            "toolkit.telemetry.shutdownPingSender.enabled\", false",
            "toolkit.telemetry.firstShutdownPing.enabled\", false",
            "toolkit.telemetry.newProfilePing.enabled\", false",
            "toolkit.telemetry.bhrPing.enabled\", false",
            "toolkit.telemetry.updatePing.enabled\", false",
            "telemetry.fog.init_on_shutdown\", false",
            "datareporting.policy.dataSubmissionEnabled\", false",
            "datareporting.healthreport.uploadEnabled\", false",
            "browser.ping-centre.telemetry\", false",
            "browser.newtabpage.activity-stream.telemetry\", false",
            "browser.newtabpage.activity-stream.feeds.telemetry\", false",
            "browser.newtabpage.activity-stream.feeds.section.topstories\", false",
            "browser.newtabpage.activity-stream.showSponsored\", false",
            "browser.newtabpage.activity-stream.showSponsoredTopSites\", false",
            "browser.search.serpEventTelemetryCategorization.enabled\", false",
            "dom.security.unexpected_system_load_telemetry_enabled\", false",
            "network.trr.confirmation_telemetry_enabled\", false",
            "security.certerrors.recordEventTelemetry\", false",
            "security.protectionspopup.recordEventTelemetry\", false",
            "privacy.trackingprotection.origin_telemetry.enabled\", false",
            "browser.tabs.crashReporting.sendReport\", false",
            "browser.crashReports.unsubmittedCheck.autoSubmit2\", false",
            "app.normandy.api_url\", \"\"",
            "app.normandy.enabled\", false",
            "app.shield.optoutstudies.enabled\", false",
            "browser.attribution.enabled\", false",
            "browser.discovery.enabled\", false",
            "browser.topsites.contile.enabled\", false",
            "browser.partners.bookmarks.useShortcuts\", false",
            "extensions.getAddons.showPane\", false",
            "browser.urlbar.suggest.quicksuggest.nonsponsored\", false",
            "browser.urlbar.suggest.quicksuggest.sponsored\", false",
            "browser.urlbar.quicksuggest.enabled\", false",
            "toolkit.coverage.endpoint.base\", \"\"",
            "toolkit.coverage.opt-out\", true",
            "breakpad.reportURL\", \"\"",
            "browser.newtabpage.activity-stream.telemetry.structuredIngestion.endpoint\", \"\"",
            "app.update.enabled\", false",
            "app.update.auto\", false",
            "app.update.url\", \"\"",
            "app.update.background.enabled\", false",
            "app.update.background.scheduling.enabled\", false",
            "app.update.background.allowUpdatesForUnelevatedInstallations\", false",
            "app.update.service.enabled\", false",
            "app.update.staging.enabled\", false",
            "app.update.BITS.enabled\", false",
            "app.update.langpack.enabled\", false",
            "app.update.checkInstallTime\", false",
            "app.update.disabledForTesting\", true",
            "extensions.update.enabled\", false",
            "extensions.update.autoUpdateDefault\", false",
            "extensions.update.url\", \"\"",
            "extensions.update.background.url\", \"\"",
            "extensions.systemAddon.update.enabled\", false",
            "extensions.systemAddon.update.url\", \"\"",
            "extensions.getAddons.cache.enabled\", false",
            "extensions.blocklist.enabled\", false",
            "extensions.blocklist.softblock.enabled\", false",
            "extensions.blocklist.detailsURL\", \"\"",
            "extensions.blocklist.itemURL\", \"\"",
            "extensions.blocklist.addonItemURL\", \"\"",
            "media.gmp-manager.url\", \"\"",
            "media.gmp-manager.url.override\", \"\"",
            "media.gmp-manager.updateEnabled\", false",
            "media.gmp-manager.chromium-update-url\", \"\"",
            "media.gmp-widevinecdm.allow-chromium-update\", false",
            "media.gmp-widevinecdm.force-chromium-update\", false",
            "browser.search.update\", false",
            "browser.region.update.enabled\", false",
            "browser.region.network.url\", \"\"",
            "browser.safebrowsing.provider.google.updateURL\", \"\"",
            "browser.safebrowsing.provider.google.gethashURL\", \"\"",
            "browser.safebrowsing.provider.google4.updateURL\", \"\"",
            "browser.safebrowsing.provider.google4.gethashURL\", \"\"",
            "browser.safebrowsing.provider.google4.dataSharing.enabled\", false",
            "browser.safebrowsing.provider.google4.dataSharingURL\", \"\"",
            "browser.safebrowsing.provider.google5.enabled\", false",
            "browser.safebrowsing.provider.google5.updateURL\", \"\"",
            "browser.safebrowsing.provider.google5.gethashURL\", \"\"",
            "browser.safebrowsing.provider.mozilla.updateURL\", \"\"",
            "browser.safebrowsing.provider.mozilla.gethashURL\", \"\"",
            "browser.safebrowsing.reportPhishURL\", \"\"",
            "browser.newtabpage.activity-stream.unifiedAds.endpoint\", \"\"",
            "browser.newtabpage.activity-stream.unifiedAds.tiles.enabled\", false",
            "browser.newtabpage.activity-stream.unifiedAds.spocs.enabled\", false",
            "browser.newtabpage.activity-stream.unifiedAds.adsFeed.enabled\", false",
        ];
        for pref in required {
            assert!(
                ZERO_TELEMETRY_USER_JS.contains(pref),
                "missing locked pref: {pref}"
            );
        }
        // No outgoing telemetry/update channels may remain.
        assert!(!ZERO_TELEMETRY_USER_JS.contains("update.xml"));
        assert!(!ZERO_TELEMETRY_USER_JS.contains("pingsender"));
        assert!(!ZERO_TELEMETRY_USER_JS.contains("mozilla.org/telemetry"));
        assert!(!ZERO_TELEMETRY_USER_JS.contains("https://"));
        assert!(!ZERO_TELEMETRY_USER_JS.contains("http://"));
        assert!(!ZERO_TELEMETRY_USER_JS.contains("toolkit.telemetry.fog.init_on_shutdown"));
    }

    #[test]
    fn write_profile_files_writes_both_pref_files() {
        let dir = std::env::temp_dir().join(format!("cross-privacy-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let extra = "user_pref(\"browser.startup.page\", 0);\n";
        write_profile_files(&dir, extra).unwrap();
        for name in ["user.js", "prefs.js"] {
            let text = std::fs::read_to_string(dir.join(name)).unwrap();
            assert!(text.contains("user_pref(\"telemetry.fog.init_on_shutdown\", false);"));
            assert!(text.contains("user_pref(\"media.gmp-manager.updateEnabled\", false);"));
            assert!(
                text.contains("user_pref(\"media.gmp-widevinecdm.allow-chromium-update\", false);")
            );
            assert!(text.contains("user_pref(\"extensions.systemAddon.update.enabled\", false);"));
            assert!(text.contains("user_pref(\"extensions.update.enabled\", false);"));
            assert!(text.contains("user_pref(\"app.update.background.enabled\", false);"));
            assert!(text.contains("user_pref(\"app.update.disabledForTesting\", true);"));
            assert!(text.contains(extra.trim()));
            assert!(!text.contains("https://"));
            assert!(!text.contains("update.xml"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn privacy_defaults_block_trackers_and_fingerprinting() {
        let required = [
            "privacy.trackingprotection.enabled\", true",
            "privacy.trackingprotection.socialtracking.enabled\", true",
            "privacy.trackingprotection.cryptomining.enabled\", true",
            "privacy.trackingprotection.fingerprinting.enabled\", true",
            "network.cookie.cookieBehavior\", 5",
            "browser.contentblocking.category\", \"strict\"",
            "browser.safebrowsing.malware.enabled\", true",
            "browser.safebrowsing.phishing.enabled\", true",
            "dom.security.https_only_mode\", true",
            "browser.ml.enable\", false",
        ];
        for pref in required {
            assert!(
                ZERO_TELEMETRY_USER_JS.contains(pref),
                "missing privacy default: {pref}"
            );
        }
    }
}
